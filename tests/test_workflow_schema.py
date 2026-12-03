"""Check the versioned fixture schema and its application to workflow examples."""

import json
from pathlib import Path
import unittest

from jsonschema import Draft202012Validator

from tools.spec_harness import validate_workflow


ROOT = Path(__file__).resolve().parents[1]


def read_json(path: str):
    return json.loads((ROOT / path).read_text(encoding="utf-8"))


class WorkflowSchemaTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        schema = read_json("schemas/workflow.schema.json")
        Draft202012Validator.check_schema(schema)
        cls.validator = Draft202012Validator(schema)

    def test_both_workflow_examples_validate_and_compile(self) -> None:
        for name in ("draft", "email"):
            with self.subTest(example=name):
                workflow = read_json(f"examples/spreadsheet_report_{name}.json")
                self.validator.validate(workflow)
                self.assertEqual(len(validate_workflow(workflow)), len(workflow["nodes"]))

    def test_node_variants_reject_foreign_fields_and_invalid_values(self) -> None:
        common = {"id": "step", "depends_on": []}
        cases = (
            {"kind": "approval", "role": "reviewer"},
            {"kind": "agent", "role": "writer", "model_profile": "test",
             "max_turns": 2, "tool": "tables.inspect"},
            {"kind": "agent", "role": "writer", "max_turns": 2},
            {"kind": "connector", "tool": "http.post"},
            {"kind": "tool", "tool": "email.send"},
            {"kind": "tool", "tool": "tables.inspect", "id": "step\n"},
        )
        for fields in cases:
            with self.subTest(fields=fields):
                workflow = read_json("examples/spreadsheet_report_email.json")
                workflow["nodes"] = [common | fields]
                self.assertFalse(self.validator.is_valid(workflow))

    def test_unsupported_versions_and_offline_connectors_are_rejected(self) -> None:
        for change in ({"schema_version": 2}, {"network_mode": "strict_offline"}):
            with self.subTest(change=change):
                workflow = read_json("examples/spreadsheet_report_email.json")
                self.assertFalse(self.validator.is_valid(workflow | change))
