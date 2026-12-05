"""Exercise the guided fixture without a live inference dependency."""

from contextlib import nullcontext, redirect_stderr
from io import StringIO
import json
from pathlib import Path
from subprocess import CompletedProcess
import unittest
from unittest.mock import Mock, patch

from scripts import assist_sales_mapping as assistant


class AssistedSalesMappingTests(unittest.TestCase):
    def test_declined_or_unsupported_choice_does_not_dispatch(self) -> None:
        backend = Mock(manifest={"revision": "fixture"})
        backend.complete.side_effect = lambda prompt, **_: prompt + '{"column":"amount"}'
        with patch.object(assistant, "local_cpu_backend", return_value=nullcontext(backend)), \
             patch.object(assistant.subprocess, "run") as run:
            for selection in ("", "order_id"):
                with self.subTest(selection=selection), self.assertRaisesRegex(ValueError, "supported amount"):
                    assistant.guided_preview(Path("backend"), Path("model"), Path("driver"), lambda _: selection)
            run.assert_not_called()

    def test_confirmation_can_correct_the_candidates_proposal(self) -> None:
        backend = Mock(manifest={"revision": "fixture"})
        backend.complete.side_effect = lambda prompt, **_: prompt + '{"column":"order_id"}'
        responses = Mock(return_value="amount\n")
        with patch.object(assistant, "local_cpu_backend", return_value=nullcontext(backend)), \
             patch.object(assistant.subprocess, "run", return_value=CompletedProcess([], 0, '{"total":"10.00"}')) as run:
            result = assistant.guided_preview(Path("backend"), Path("model"), Path("driver"), responses)
        self.assertIn("order_id", responses.call_args.args[0])
        self.assertEqual(result["mapping_review"]["confirmed_column"], "amount")
        self.assertEqual(result["mapping_review"]["proposed_column"], "order_id")
        self.assertEqual(result["preview"]["total"], "10.00")
        self.assertEqual(run.call_args.args[0][1:], ["confirmed", assistant.sys.executable, "amount"])

    def test_duplicate_column_keys_do_not_create_a_proposal(self) -> None:
        backend = Mock(manifest={"revision": "fixture"})
        backend.complete.side_effect = lambda prompt, **_: prompt + '{"column":"order_id","column":"amount"}'
        responses = Mock(return_value="")
        with (patch.object(assistant, "local_cpu_backend", return_value=nullcontext(backend)),
              patch.object(assistant.subprocess, "run") as run,
              self.assertRaisesRegex(ValueError, "supported amount")):
            assistant.guided_preview(Path("backend"), Path("model"), Path("driver"), responses)
        self.assertIn("unavailable", responses.call_args.args[0])
        run.assert_not_called()

    def test_prompts_on_stderr_and_leaves_stdout_for_the_preview(self) -> None:
        stderr = StringIO()
        with patch("sys.stdin", StringIO("amount\n")), redirect_stderr(stderr):
            self.assertEqual(assistant.ask_operator("Confirm: "), "amount\n")
        self.assertEqual(stderr.getvalue(), "Confirm: ")

    def test_cli_reports_preview_or_returns_a_nonzero_error(self) -> None:
        args = ["assist_sales_mapping.py", "archive", "model"]
        with patch("sys.argv", args), patch.object(assistant, "guided_preview") as run:
            with patch("builtins.print") as output:
                run.return_value = {"preview": {"total": "10.00"}}
                assistant.main()
                self.assertEqual(json.loads(output.call_args.args[0]), run.return_value)
            run.side_effect = ValueError("unsupported")
            with redirect_stderr(StringIO()), self.assertRaises(SystemExit) as raised:
                assistant.main()
            self.assertEqual(raised.exception.code, 1)
