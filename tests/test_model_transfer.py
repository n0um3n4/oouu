"""Exercise resumable transfer framing without contacting a model provider."""

from io import BytesIO
import unittest
from unittest.mock import patch
from urllib.request import Request

from scripts import model_transfer as transfer

SOURCE = "https://huggingface.co/Qwen/revision/test.gguf"


class Response(BytesIO):
    def __init__(self, status: int, data: bytes, **headers: str) -> None:
        super().__init__(data)
        self.status = status
        self._headers = headers

    def getheader(self, header: str) -> str | None:
        return self._headers.get(header)


class ModelTransferTests(unittest.TestCase):
    def test_uses_only_approved_https_redirects_and_the_explicit_range(self) -> None:
        redirect = transfer.ApprovedRedirects()
        request = Request(SOURCE, headers={"Range": "bytes=4-"})
        redirected = redirect.redirect_request(
            request, None, 302, "Found", {}, "https://us.aws.cdn.hf.co/artifact?signature=fixture",
        )
        self.assertEqual(redirected.get_header("Range"), "bytes=4-")
        self.assertEqual(redirected.host, "us.aws.cdn.hf.co")
        for url in (
            "http://huggingface.co/model",
            "https://example.invalid/artifact",
            "https://huggingface.co@example.invalid/artifact",
            "https://huggingface.co:8443/artifact",
            "https://huggingface.co/artifact#redirect",
        ):
            with self.subTest(url=url), self.assertRaises(transfer.TransferError):
                redirect.redirect_request(request, None, 302, "Found", {}, url)

        with patch.object(transfer, "build_opener") as build:
            for offset in (0, 4):
                transfer.open_download(SOURCE, offset)
                opener = build.return_value
                outgoing = opener.open.call_args.args[0]
                self.assertEqual(outgoing.get_header("Accept-encoding"), "identity")
                self.assertEqual(outgoing.get_header("Range"), "bytes=4-" if offset else None)
                self.assertEqual(opener.open.call_args.kwargs["timeout"], 15)
            self.assertEqual(build.call_args.args[0].proxies, {})
            with self.assertRaises(transfer.TransferError):
                transfer.open_download("https://us.aws.cdn.hf.co/unpinned", 0)
            self.assertEqual(build.call_count, 2)

    def test_appends_a_verified_range_or_restarts_a_whole_response(self) -> None:
        for response, starting, expected in (
            (Response(206, b"efgh", **{"Content-Range": "bytes 4-7/8", "Content-Length": "4"}),
             b"abcd", b"abcdefgh"),
            (Response(200, b"ABCDEFGH", **{"Content-Encoding": "identity"}),
             b"abcd", b"ABCDEFGH"),
        ):
            target = BytesIO(starting)
            with patch.object(transfer, "open_download", return_value=response) as open_response:
                transfer.transfer_model(SOURCE, target, len(starting), len(expected))
            self.assertEqual(target.getvalue(), expected)
            open_response.assert_called_once_with(SOURCE, len(starting))

    def test_refuses_unexpected_headers_before_changing_partial_data(self) -> None:
        for status, headers in (
            (200, {"Content-Range": "bytes 0-7/8"}),
            (206, {"Content-Range": "bytes 3-7/8"}),
            (206, {"Content-Range": "bytes 4-7/9"}),
            (206, {}),
            (201, {}),
            (200, {"Content-Encoding": "gzip"}),
            (200, {"Content-Length": "9"}),
        ):
            with self.subTest(status=status, headers=headers):
                data = BytesIO(b"abcd")
                with patch.object(transfer, "open_download", return_value=Response(status, b"", **headers)):
                    with self.assertRaises(transfer.TransferError):
                        transfer.transfer_model(SOURCE, data, 4, 8)
                self.assertEqual(data.getvalue(), b"abcd")
        for offset in (-1, 8, 9):
            with self.assertRaises(transfer.TransferError):
                transfer.transfer_model(SOURCE, BytesIO(), offset, 8)

    def test_caps_writes_and_leaves_a_short_response_available_for_resume(self) -> None:
        for body, expected, exception in (
            (b"abcdef", b"abcdef", transfer.TransferInterrupted),
            (b"abcdefghi", b"abcdefgh", transfer.TransferError),
        ):
            target = BytesIO()
            with patch.object(transfer, "open_download", return_value=Response(200, body)):
                with self.assertRaises(exception):
                    transfer.transfer_model(SOURCE, target, 0, 8)
            self.assertEqual(target.getvalue(), expected)

    def test_handles_short_local_writes_and_refuses_a_stalled_file(self) -> None:
        for can_write in (True, False):
            target = BytesIO()
            write = target.write
            with patch.object(transfer, "open_download", return_value=Response(200, b"abc")), \
                 patch.object(target, "write", side_effect=lambda data: write(data[:1]) if can_write else 0):
                if can_write:
                    transfer.transfer_model(SOURCE, target, 0, 3)
                else:
                    with self.assertRaises(OSError):
                        transfer.transfer_model(SOURCE, target, 0, 3)
            self.assertEqual(target.getvalue(), b"abc" if can_write else b"")
