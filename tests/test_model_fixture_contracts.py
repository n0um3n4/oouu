"""Check versioned model metadata and hypothetical residency fixtures."""

import json
from pathlib import Path
import unittest

from jsonschema import Draft202012Validator

from tools.spec_harness import SpecError, residency_peaks, validate_model_manifest


ROOT = Path(__file__).resolve().parents[1]


def load(path: str):
    return json.loads((ROOT / path).read_text(encoding="utf-8"))


def validator(name: str) -> Draft202012Validator:
    schema = load(f"schemas/{name}.schema.json")
    Draft202012Validator.check_schema(schema)
    return Draft202012Validator(schema)


class ModelFixtureContractsTests(unittest.TestCase):
    def test_model_metadata_state_combinations(self) -> None:
        check = validator("model-manifest")
        manifest = load("examples/model_manifest.fixture.json")
        for fixture, status, valid in (
            (True, "fixture_only", True),
            (True, "qualified", False),
            (False, "fixture_only", False),
            (False, "candidate", True),
            (False, "qualified", True),
        ):
            with self.subTest(fixture=fixture, status=status):
                value = manifest | {"fixture_only": fixture, "qualification": status}
                self.assertEqual(check.is_valid(value), valid)
                if valid:
                    validate_model_manifest(value)
                else:
                    with self.assertRaises(SpecError):
                        validate_model_manifest(value)

    def test_model_schema_rejects_blank_license_and_trailing_newline(self) -> None:
        check = validator("model-manifest")
        manifest = load("examples/model_manifest.fixture.json")
        self.assertFalse(check.is_valid(manifest | {"license_id": " \t\n"}))
        self.assertFalse(check.is_valid(manifest | {"revision": manifest["revision"] + "\n"}))
        self.assertFalse(check.is_valid(manifest | {"schema_version": 2}))

    def test_residency_requires_canonical_map_keys_and_hypothetical_source(self) -> None:
        check = validator("residency-plan")
        plan = load("examples/model_residency.fixture.json")
        check.validate(plan)
        self.assertEqual(residency_peaks(plan), (3584, 5632, 3328))
        self.assertFalse(check.is_valid(plan | {"models": {"Invalid": {"fixed_mib": 1}}}))
        self.assertFalse(check.is_valid(plan | {"agents": {"valid\n": {"model": "a", "context_mib": 0}}}))
        self.assertFalse(check.is_valid(plan | {"source_kind": "measured"}))
