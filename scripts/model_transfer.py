"""Transfer a pinned model over approved HTTPS origins."""

from http.client import HTTPResponse
from typing import BinaryIO
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, ProxyHandler, Request, build_opener

ORIGIN = "huggingface.co"
APPROVED_HOSTS = frozenset({ORIGIN, "us.aws.cdn.hf.co", "cas-bridge.xethub.hf.co"})
CHUNK_BYTES = 256 * 1024
NETWORK_TIMEOUT_SECONDS = 15


class TransferError(ValueError):
    """The response cannot be used to assemble the pinned artifact."""


class TransferInterrupted(TransferError):
    """A response ended before its declared byte range was complete."""


def require_https_origin(url: str, hosts: frozenset[str]) -> None:
    origin = urlsplit(url)
    if origin.scheme != "https" or origin.netloc not in hosts or origin.fragment:
        raise TransferError("The model source must use an approved HTTPS address.")


class ApprovedRedirects(HTTPRedirectHandler):
    max_redirections = 4
    max_repeats = 1

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        require_https_origin(newurl, APPROVED_HOSTS)
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def open_download(url: str, offset: int) -> HTTPResponse:
    require_https_origin(url, frozenset({ORIGIN}))
    headers = {"Accept-Encoding": "identity"}
    if offset:
        headers["Range"] = f"bytes={offset}-"
    # Use the system TLS trust store and a direct connection without proxy or
    # credential discovery. Only the pinned origin and approved redirects are used.
    opener = build_opener(ProxyHandler({}), ApprovedRedirects())
    return opener.open(Request(url, headers=headers), timeout=NETWORK_TIMEOUT_SECONDS)


def response_offset(response: HTTPResponse, offset: int, size: int) -> int:
    content_range = response.getheader("Content-Range")
    if response.status == 200 and content_range is None:
        return 0
    if response.status == 206 and offset and content_range == f"bytes {offset}-{size - 1}/{size}":
        return offset
    raise TransferError("The model server returned an unexpected byte range.")


def transfer_model(url: str, target: BinaryIO, offset: int, size: int) -> None:
    """Append a matching range or restart staging when the server sends the whole file."""
    if not 0 <= offset < size:
        raise TransferError("The saved byte range exceeds the pinned model length.")
    with open_download(url, offset) as response:
        start = response_offset(response, offset, size)
        remaining = size - start
        if response.getheader("Content-Encoding") not in (None, "identity"):
            raise TransferError("The model server returned an unexpected encoding.")
        if response.getheader("Content-Length") not in (None, str(remaining)):
            raise TransferError("The model response length differs from its catalog entry.")

        target.seek(start)
        target.truncate()
        while remaining:
            chunk = response.read1(min(CHUNK_BYTES, remaining))
            if not chunk:
                raise TransferInterrupted("The model transfer ended early. Resume the download to continue.")
            pending = memoryview(chunk)
            while pending:
                written = target.write(pending)
                if not written:
                    raise OSError("The staging file stopped accepting bytes.")
                pending = pending[written:]
            remaining -= len(chunk)
        if response.read(1):
            raise TransferError("The model response exceeds its pinned byte length.")
