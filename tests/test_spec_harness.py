"""Executable contract tests for the small reference specification harness.

These tests do not exercise an agent runtime, model inference, containment,
SMTP transport, or production authorization.  Fixtures are synthetic.
"""

from __future__ import annotations

from copy import deepcopy
import csv
from decimal import Decimal, localcontext
from hashlib import sha256
import json
from pathlib import Path
import random
import unittest

from jsonschema import Draft202012Validator, ValidationError

from tools.spec_harness import (
    SpecError,
    canonical_digest,
    mail_transition,
    residency_peaks,
    sum_amounts,
    validate_model_manifest,
    validate_workflow,
)

ROOT = Path(__file__).resolve().parents[1]


def fixture(name: str):
    return json.loads((ROOT / "examples" / name).read_text(encoding="utf-8"))


def schema(name: str):
    return Draft202012Validator(
        json.loads((ROOT / "schemas" / name).read_text(encoding="utf-8"))
    )


def tool(node_id: str, dependencies=()):
    return {
        "id": node_id,
        "kind": "tool",
        "depends_on": list(dependencies),
        "tool": "tables.inspect",
    }


def agent(node_id: str, dependencies=(), turns: int = 2):
    return {
        "id": node_id,
        "kind": "agent",
        "depends_on": list(dependencies),
        "role": "analyst",
        "model_profile": "analyst-small",
        "max_turns": turns,
    }


def workflow(nodes=None, mode="strict_offline"):
    return {
        "schema_version": 1,
        "id": "contract-test",
        "network_mode": mode,
        "limits": {"max_agent_turns": 8, "timeout_seconds": 600},
        "nodes": [tool("inspect")] if nodes is None else nodes,
    }


def assert_topology(case, nodes, order):
    """Check graph semantics without duplicating the topological algorithm."""
    case.assertEqual(set(order), {node["id"] for node in nodes})
    case.assertEqual(len(order), len(nodes))
    positions = {node_id: index for index, node_id in enumerate(order)}
    for node in nodes:
        for dependency in node["depends_on"]:
            case.assertLess(positions[dependency], positions[node["id"]])


class ExampleContractTests(unittest.TestCase):
    def test_all_json_examples_conform_to_their_declared_schemas(self):
        pairs = [
            ("spreadsheet_report_draft.json", "workflow.schema.json"),
            ("spreadsheet_report_email.json", "workflow.schema.json"),
            ("model_manifest.fixture.json", "model-manifest.schema.json"),
            ("model_residency.fixture.json", "residency-plan.schema.json"),
        ]
        for example, contract in pairs:
            with self.subTest(example=example):
                validator = schema(contract)
                validator.check_schema(validator.schema)
                validator.validate(fixture(example))

    def test_example_draft_has_no_external_effect_and_dependencies_hold(self):
        value = fixture("spreadsheet_report_draft.json")
        order = validate_workflow(value)
        self.assertEqual(value["network_mode"], "strict_offline")
        self.assertFalse(any(node["kind"] == "connector" for node in value["nodes"]))
        assert_topology(self, value["nodes"], order)
        self.assertLess(order.index("calculate"), order.index("verify"))
        self.assertLess(order.index("verify"), order.index("draft"))

    def test_example_email_requires_review_after_the_report(self):
        value = fixture("spreadsheet_report_email.json")
        order = validate_workflow(value)
        assert_topology(self, value["nodes"], order)
        self.assertLess(order.index("render"), order.index("review"))
        self.assertLess(order.index("review"), order.index("send"))

    def test_synthetic_model_example_cannot_be_production_admitted(self):
        value = fixture("model_manifest.fixture.json")
        validate_model_manifest(value)
        with self.assertRaises(SpecError):
            validate_model_manifest(value, production=True)

    def test_residency_example_has_independent_expected_peak_totals(self):
        value = fixture("model_residency.fixture.json")
        self.assertEqual(residency_peaks(value), (3584, 5632, 3328))

    def test_sales_example_is_single_currency_and_totals_exactly(self):
        with (ROOT / "examples" / "sales.fixture.csv").open(
            newline="", encoding="utf-8"
        ) as stream:
            rows = list(csv.DictReader(stream))
        self.assertEqual({row["currency"] for row in rows}, {"MXN"})
        self.assertEqual(len({row["order_id"] for row in rows}), len(rows))
        self.assertEqual(sum_amounts([row["amount"] for row in rows]), "10.00")

    def test_schema_layer_closes_unknown_fields(self):
        for example, contract in [
            ("spreadsheet_report_draft.json", "workflow.schema.json"),
            ("model_manifest.fixture.json", "model-manifest.schema.json"),
            ("model_residency.fixture.json", "residency-plan.schema.json"),
        ]:
            with self.subTest(example=example):
                value = fixture(example)
                value["unexpected_authority"] = True
                with self.assertRaises(ValidationError):
                    schema(contract).validate(value)


class WorkflowTests(unittest.TestCase):
    def test_minimum_workflow_and_identifier_boundaries(self):
        for node_id in ["a", "a" * 64, "a_1-z"]:
            with self.subTest(node_id=node_id):
                value = workflow([tool(node_id)])
                value["id"] = node_id
                self.assertEqual(validate_workflow(value), (node_id,))

    def test_limits_accept_inclusive_upper_bounds(self):
        value = workflow([agent("plan", turns=64)])
        value["limits"] = {"max_agent_turns": 64, "timeout_seconds": 86400}
        self.assertEqual(validate_workflow(value), ("plan",))

    def test_128_node_chain_is_valid(self):
        nodes = [tool("n0")]
        nodes.extend(tool(f"n{i}", [f"n{i-1}"]) for i in range(1, 128))
        value = workflow(list(reversed(nodes)))
        result = validate_workflow(value)
        assert_topology(self, value["nodes"], result)
        self.assertEqual(result[0], "n0")
        self.assertEqual(result[-1], "n127")

    def test_diamond_and_disconnected_roots_preserve_all_dependencies(self):
        nodes = [
            tool("join", ["left", "right"]),
            agent("right", ["root"]),
            tool("free"),
            tool("left", ["root"]),
            tool("root"),
        ]
        result = validate_workflow(workflow(nodes))
        assert_topology(self, nodes, result)

    def test_permuting_node_declarations_keeps_graph_semantics(self):
        nodes = [tool("a"), tool("b", ["a"]), tool("c", ["a"]), tool("d", ["b", "c"])]
        rng = random.Random(7301)
        for _ in range(20):
            rng.shuffle(nodes)
            with self.subTest(order=[node["id"] for node in nodes]):
                assert_topology(self, nodes, validate_workflow(workflow(deepcopy(nodes))))

    def test_validation_does_not_mutate_workflow(self):
        value = fixture("spreadsheet_report_email.json")
        before = deepcopy(value)
        validate_workflow(value)
        self.assertEqual(value, before)

    def test_root_requires_an_object(self):
        for value in [None, [], "workflow", 1, True]:
            with self.subTest(value=value), self.assertRaises(SpecError):
                validate_workflow(value)

    def test_schema_version_is_exact_integer_one(self):
        for version in [None, True, False, 1.0, "1", 0, 2, [], {}]:
            value = workflow()
            value["schema_version"] = version
            with self.subTest(version=version), self.assertRaises(SpecError):
                validate_workflow(value)
        value = workflow()
        del value["schema_version"]
        with self.assertRaises(SpecError):
            validate_workflow(value)

    def test_rejects_invalid_workflow_identifiers(self):
        for identifier in [None, 12, "", "Upper", "1abc", "a b", "a/b", "a\n", "a" * 65]:
            value = workflow()
            value["id"] = identifier
            with self.subTest(identifier=identifier), self.assertRaises(SpecError):
                validate_workflow(value)

    def test_network_mode_is_a_known_string(self):
        for mode in [None, "", "online", True, [], {}, 1]:
            with self.subTest(mode=mode), self.assertRaises(SpecError):
                validate_workflow(workflow(mode=mode))

    def test_limits_must_be_an_object(self):
        for limits in [None, [], "limits", 1]:
            value = workflow()
            value["limits"] = limits
            with self.subTest(limits=limits), self.assertRaises(SpecError):
                validate_workflow(value)

    def test_execution_limits_reject_nonintegers_nonpositive_and_excess(self):
        for key, too_large in [("max_agent_turns", 65), ("timeout_seconds", 86401)]:
            for number in [None, True, False, 1.0, "1", -1, 0, too_large]:
                value = workflow()
                value["limits"][key] = number
                with self.subTest(key=key, number=number), self.assertRaises(SpecError):
                    validate_workflow(value)

    def test_nodes_require_nonempty_bounded_array(self):
        for nodes in [None, {}, "nodes", [], [tool(f"n{i}") for i in range(129)]]:
            value = workflow()
            value["nodes"] = nodes
            with self.subTest(type=type(nodes).__name__, length=len(nodes) if isinstance(nodes, list) else None):
                with self.assertRaises(SpecError):
                    validate_workflow(value)

    def test_each_node_is_an_object_with_a_valid_unique_id(self):
        for bad in [None, [], "node", 2]:
            with self.subTest(node=bad), self.assertRaises(SpecError):
                validate_workflow(workflow([bad]))
        for node_id in [None, 3, "", "bad.id", "z" * 65]:
            with self.subTest(node_id=node_id), self.assertRaises(SpecError):
                validate_workflow(workflow([tool(node_id)]))
        with self.assertRaises(SpecError):
            validate_workflow(workflow([tool("same"), tool("same")]))

    def test_node_kind_must_be_a_supported_string(self):
        for kind in [None, "shell", "", [], {}, True]:
            node = tool("a")
            node["kind"] = kind
            with self.subTest(kind=kind), self.assertRaises(SpecError):
                validate_workflow(workflow([node]))

    def test_dependencies_are_valid_unique_identifiers_in_an_array(self):
        for dependencies in [None, "root", {}, [None], [12], ["bad/path"], ["root", "root"]]:
            node = tool("a")
            node["depends_on"] = dependencies
            with self.subTest(dependencies=dependencies), self.assertRaises(SpecError):
                validate_workflow(workflow([tool("root"), node]))

    def test_unknown_dependency_fails(self):
        with self.assertRaises(SpecError):
            validate_workflow(workflow([tool("a", ["absent"])]))

    def test_self_cycle_and_longer_cycle_fail_even_with_valid_component(self):
        cases = [
            [tool("a", ["a"])],
            [tool("a", ["b"]), tool("b", ["a"])],
            [tool("root"), tool("a", ["b"]), tool("b", ["c"]), tool("c", ["a"])],
        ]
        for nodes in cases:
            with self.subTest(nodes=nodes), self.assertRaises(SpecError):
                validate_workflow(workflow(nodes))

    def test_agent_requires_valid_role_and_model_profile(self):
        for field in ["role", "model_profile"]:
            for invalid in [None, "", "../profile", "Upper", [], 1]:
                node = agent("a")
                node[field] = invalid
                with self.subTest(field=field, invalid=invalid), self.assertRaises(SpecError):
                    validate_workflow(workflow([node]))
            node = agent("a")
            del node[field]
            with self.subTest(missing=field), self.assertRaises(SpecError):
                validate_workflow(workflow([node]))

    def test_agent_turns_are_integer_positive_and_within_run_budget(self):
        for turns in [None, True, 1.5, "2", 0, -1, 9]:
            with self.subTest(turns=turns), self.assertRaises(SpecError):
                validate_workflow(workflow([agent("a", turns=turns)]))

    def test_tool_and_connector_require_nonempty_tool_names(self):
        for kind in ["tool", "connector"]:
            for name in [None, "", 42, [], {}]:
                node = {"id": "a", "kind": kind, "depends_on": [], "tool": name}
                with self.subTest(kind=kind, name=name), self.assertRaises(SpecError):
                    validate_workflow(workflow([node], mode="connectors_only"))

    def test_offline_workflow_rejects_external_connector_even_with_approval(self):
        value = fixture("spreadsheet_report_email.json")
        value["network_mode"] = "strict_offline"
        with self.assertRaises(SpecError):
            validate_workflow(value)

    def test_unknown_external_connector_is_not_a_new_egress_capability(self):
        value = fixture("spreadsheet_report_email.json")
        value["nodes"][-1]["tool"] = "http.post"
        with self.assertRaises(SpecError):
            validate_workflow(value)

    def test_email_cannot_be_disguised_as_an_ordinary_tool_agent_or_approval(self):
        for kind in ["tool", "agent", "approval"]:
            node = agent("a") if kind == "agent" else tool("a")
            node.update(kind=kind, tool="email.send")
            with self.subTest(kind=kind), self.assertRaises(SpecError):
                validate_workflow(workflow([node], mode="connectors_only"))

    def test_connector_requires_approval_on_its_own_ancestry(self):
        cases = [
            [{"id": "send", "kind": "connector", "depends_on": [], "tool": "email.send"}],
            [tool("draft"), {"id": "review", "kind": "approval", "depends_on": ["draft"]},
             {"id": "send", "kind": "connector", "depends_on": ["draft"], "tool": "email.send"}],
            [tool("draft"), {"id": "send", "kind": "connector", "depends_on": ["draft"], "tool": "email.send"},
             {"id": "review", "kind": "approval", "depends_on": ["send"]}],
        ]
        for nodes in cases:
            with self.subTest(nodes=nodes), self.assertRaises(SpecError):
                validate_workflow(workflow(nodes, mode="connectors_only"))

    def test_transitive_approval_is_a_valid_static_lint(self):
        nodes = [
            tool("draft"),
            {"id": "review", "kind": "approval", "depends_on": ["draft"]},
            tool("freeze", ["review"]),
            {"id": "send", "kind": "connector", "depends_on": ["freeze"], "tool": "email.send"},
        ]
        order = validate_workflow(workflow(nodes, mode="connectors_only"))
        assert_topology(self, nodes, order)
        self.assertLess(order.index("review"), order.index("send"))


class ManifestTests(unittest.TestCase):
    def setUp(self):
        self.value = fixture("model_manifest.fixture.json")

    def test_nonfixture_metadata_requires_qualification_in_production(self):
        self.value.update(fixture_only=False, qualification="qualified", license_id="reviewed-example")
        validate_model_manifest(self.value, production=True)
        # This only checks metadata: no model exists, is fetched, or is licensed by this test.

    def test_candidate_can_be_inspected_but_is_not_production_qualified(self):
        self.value.update(fixture_only=False, qualification="candidate")
        validate_model_manifest(self.value)
        with self.assertRaises(SpecError):
            validate_model_manifest(self.value, production=True)

    def test_production_rejects_all_missing_or_unqualified_statuses(self):
        self.value["fixture_only"] = False
        for qualification in [None, "", "fixture_only", "candidate", "almost", True, []]:
            value = deepcopy(self.value)
            value["qualification"] = qualification
            with self.subTest(qualification=qualification), self.assertRaises(SpecError):
                validate_model_manifest(value, production=True)

    def test_manifest_is_an_object_and_is_not_mutated(self):
        before = deepcopy(self.value)
        validate_model_manifest(self.value)
        self.assertEqual(self.value, before)
        for value in [None, [], 1, "manifest"]:
            with self.subTest(value=value), self.assertRaises(SpecError):
                validate_model_manifest(value)

    def test_schema_version_is_exact_integer_one(self):
        for version in [None, True, False, 1.0, "1", 2, []]:
            value = deepcopy(self.value)
            value["schema_version"] = version
            with self.subTest(version=version), self.assertRaises(SpecError):
                validate_model_manifest(value)

    def test_model_identifier_is_valid(self):
        for identifier in [None, "", "MODEL", "../x", 3]:
            value = deepcopy(self.value)
            value["id"] = identifier
            with self.subTest(identifier=identifier), self.assertRaises(SpecError):
                validate_model_manifest(value)

    def test_fixture_flag_is_boolean_not_an_integer(self):
        for flag in [None, 0, 1, "true", [], {}]:
            value = deepcopy(self.value)
            value["fixture_only"] = flag
            with self.subTest(flag=flag), self.assertRaises(SpecError):
                validate_model_manifest(value)

    def test_license_metadata_cannot_be_blank_or_nontext(self):
        for license_id in [None, "", "  \t\n", 1, [], {}]:
            value = deepcopy(self.value)
            value["license_id"] = license_id
            with self.subTest(license_id=license_id), self.assertRaises(SpecError):
                validate_model_manifest(value)

    def test_revision_is_an_immutable_lowercase_40_hex_pin(self):
        for revision in [None, "main", "v1.0", "1" * 39, "1" * 41, "G" * 40, "A" * 40, 1]:
            value = deepcopy(self.value)
            value["revision"] = revision
            with self.subTest(revision=revision), self.assertRaises(SpecError):
                validate_model_manifest(value)
        self.value["revision"] = "0123456789abcdef" * 2 + "01234567"
        validate_model_manifest(self.value)

    def test_artifact_is_an_object(self):
        for artifact in [None, [], "model.gguf", 1]:
            value = deepcopy(self.value)
            value["artifact"] = artifact
            with self.subTest(artifact=artifact), self.assertRaises(SpecError):
                validate_model_manifest(value)

    def test_artifact_filename_cannot_escape_or_smuggle_platform_syntax(self):
        invalid_names = [
            None, 42, "", ".gguf", ".hidden.gguf", "../model.gguf", "dir/model.gguf",
            r"dir\model.gguf", "/tmp/model.gguf", "model.bin", "model.GGUF", "C:evil.gguf",
            "two words.gguf", "x\x00.gguf", "x\n.gguf", "módelo.gguf",
        ]
        for name in invalid_names:
            value = deepcopy(self.value)
            value["artifact"]["filename"] = name
            with self.subTest(name=name), self.assertRaises(SpecError):
                validate_model_manifest(value)
        for name in ["A-1_q4.2.gguf", "1.gguf", "model.gguf"]:
            value = deepcopy(self.value)
            value["artifact"]["filename"] = name
            with self.subTest(valid=name):
                validate_model_manifest(value)

    def test_artifact_digest_requires_64_lowercase_hex_characters(self):
        for digest in [None, 1, "", "a" * 63, "a" * 65, "A" * 64, "g" * 64, "a" * 64 + "\n"]:
            value = deepcopy(self.value)
            value["artifact"]["sha256"] = digest
            with self.subTest(digest=digest), self.assertRaises(SpecError):
                validate_model_manifest(value)

    def test_artifact_size_is_a_positive_integer(self):
        for size in [None, True, 0, -1, 1.0, "123"]:
            value = deepcopy(self.value)
            value["artifact"]["size_bytes"] = size
            with self.subTest(size=size), self.assertRaises(SpecError):
                validate_model_manifest(value)


class ResidencyTests(unittest.TestCase):
    def setUp(self):
        self.value = fixture("model_residency.fixture.json")

    def test_distinct_small_specialists_fit_serially_but_not_all_resident(self):
        self.assertEqual(residency_peaks(self.value), (3584, 5632, 3328))
        self.value["waves"] = [{
            "resident_models": ["planner", "extractor", "writer"],
            "active_agents": ["planner", "mapper", "writer"],
        }]
        with self.assertRaisesRegex(SpecError, "9472 MiB"):
            residency_peaks(self.value)
        self.value["available_budget_mib"] = 9472
        self.assertEqual(residency_peaks(self.value), (9472,))

    def test_identical_model_weights_count_once_but_each_context_counts(self):
        for value in self.value["agents"].values():
            value["model"] = "planner"
        self.value["waves"] = [{
            "resident_models": ["planner"],
            "active_agents": ["planner", "mapper", "writer"],
        }]
        self.assertEqual(residency_peaks(self.value), (6144,))
        self.value["available_budget_mib"] = 6143
        with self.assertRaises(SpecError):
            residency_peaks(self.value)

    def test_idle_resident_weights_still_consume_memory(self):
        self.value["waves"] = [{"resident_models": ["planner", "writer"], "active_agents": []}]
        self.value["available_budget_mib"] = 6656
        self.assertEqual(residency_peaks(self.value), (6656,))

    def test_empty_residency_wave_still_counts_application_worker_and_reserve(self):
        self.value["waves"] = [{"resident_models": [], "active_agents": []}]
        self.assertEqual(residency_peaks(self.value), (1536,))

    def test_transition_and_retained_context_are_additional_reservations(self):
        self.value["waves"] = [deepcopy(self.value["waves"][0])]
        wave = self.value["waves"][0]
        wave.update(transition_extra_mib=100, retained_context_mib=80)
        self.value["available_budget_mib"] = 3764
        self.assertEqual(residency_peaks(self.value), (3764,))
        wave["retained_context_mib"] = 81
        with self.assertRaises(SpecError):
            residency_peaks(self.value)

    def test_more_reserved_worker_memory_can_make_an_otherwise_fitting_plan_fail(self):
        self.value["available_budget_mib"] = 5632
        self.assertEqual(max(residency_peaks(self.value)), 5632)
        self.value["worker_mib"] += 1
        with self.assertRaises(SpecError):
            residency_peaks(self.value)

    def test_validation_does_not_mutate_memory_plan(self):
        before = deepcopy(self.value)
        residency_peaks(self.value)
        self.assertEqual(self.value, before)

    def test_plan_root_schema_and_source_are_checked(self):
        for root in [None, [], 1, "plan"]:
            with self.subTest(root=root), self.assertRaises(SpecError):
                residency_peaks(root)
        for version in [None, True, False, 1.0, "1", 2, []]:
            value = deepcopy(self.value)
            value["schema_version"] = version
            with self.subTest(version=version), self.assertRaises(SpecError):
                residency_peaks(value)
        for source_kind in [None, "measured", "", True, []]:
            value = deepcopy(self.value)
            value["source_kind"] = source_kind
            with self.subTest(source_kind=source_kind), self.assertRaises(SpecError):
                residency_peaks(value)

    def test_memory_fields_reject_negative_boolean_and_noninteger_values(self):
        for key in ["available_budget_mib", "application_mib", "worker_mib", "reserve_mib"]:
            invalid_values = [None, True, False, -1, "512", 1.5]
            if key == "available_budget_mib":
                invalid_values.append(0)
            for invalid in invalid_values:
                value = deepcopy(self.value)
                value[key] = invalid
                with self.subTest(key=key, value=invalid), self.assertRaises(SpecError):
                    residency_peaks(value)

    def test_models_and_agents_are_nonempty_objects(self):
        for key in ["models", "agents"]:
            for invalid in [None, [], "items", {}]:
                value = deepcopy(self.value)
                value[key] = invalid
                with self.subTest(key=key, value=invalid), self.assertRaises(SpecError):
                    residency_peaks(value)

    def test_model_keys_values_and_fixed_memory_are_valid(self):
        value = deepcopy(self.value)
        value["models"]["Bad/Model"] = {"fixed_mib": 10}
        with self.assertRaises(SpecError):
            residency_peaks(value)
        for invalid in [None, [], 1, "model"]:
            value = deepcopy(self.value)
            value["models"]["planner"] = invalid
            with self.subTest(model=invalid), self.assertRaises(SpecError):
                residency_peaks(value)
        for size in [None, True, 0, -1, 1.5, "100"]:
            value = deepcopy(self.value)
            value["models"]["planner"]["fixed_mib"] = size
            with self.subTest(size=size), self.assertRaises(SpecError):
                residency_peaks(value)

    def test_agent_keys_values_references_and_context_are_valid(self):
        value = deepcopy(self.value)
        value["agents"]["Bad Agent"] = {"model": "planner", "context_mib": 1}
        with self.assertRaises(SpecError):
            residency_peaks(value)
        for invalid in [None, [], 1, "agent"]:
            value = deepcopy(self.value)
            value["agents"]["planner"] = invalid
            with self.subTest(agent=invalid), self.assertRaises(SpecError):
                residency_peaks(value)
        for reference in [None, "unknown", [], 1]:
            value = deepcopy(self.value)
            value["agents"]["planner"]["model"] = reference
            with self.subTest(reference=reference), self.assertRaises(SpecError):
                residency_peaks(value)
        for size in [None, True, -1, 1.5, "100"]:
            value = deepcopy(self.value)
            value["agents"]["planner"]["context_mib"] = size
            with self.subTest(size=size), self.assertRaises(SpecError):
                residency_peaks(value)

    def test_waves_are_nonempty_array_of_objects(self):
        for invalid in [None, {}, "waves", []]:
            value = deepcopy(self.value)
            value["waves"] = invalid
            with self.subTest(waves=invalid), self.assertRaises(SpecError):
                residency_peaks(value)
        for invalid in [None, [], 1, "wave"]:
            value = deepcopy(self.value)
            value["waves"] = [invalid]
            with self.subTest(wave=invalid), self.assertRaises(SpecError):
                residency_peaks(value)

    def test_wave_allocations_are_arrays_of_known_names(self):
        for field in ["resident_models", "active_agents"]:
            for invalid in [None, {}, "planner", ["missing"], [None], [[]], [1]]:
                value = deepcopy(self.value)
                value["waves"][0][field] = invalid
                with self.subTest(field=field, invalid=invalid), self.assertRaises(SpecError):
                    residency_peaks(value)

    def test_duplicate_model_or_agent_allocation_is_rejected(self):
        for field, duplicate in [("resident_models", "extractor"), ("active_agents", "mapper")]:
            value = deepcopy(self.value)
            value["waves"][0][field] = [duplicate, duplicate]
            with self.subTest(field=field), self.assertRaises(SpecError):
                residency_peaks(value)

    def test_agent_cannot_run_before_its_model_is_resident(self):
        self.value["waves"][0]["resident_models"] = ["writer"]
        with self.assertRaises(SpecError):
            residency_peaks(self.value)

    def test_transition_fields_reject_invalid_numbers(self):
        for field in ["transition_extra_mib", "retained_context_mib"]:
            for invalid in [None, True, -1, 1.5, "1"]:
                value = deepcopy(self.value)
                value["waves"][0][field] = invalid
                with self.subTest(field=field, invalid=invalid), self.assertRaises(SpecError):
                    residency_peaks(value)

    def test_zero_context_and_zero_optional_overheads_are_valid(self):
        self.value.update(application_mib=0, worker_mib=0, reserve_mib=0)
        for item in self.value["agents"].values():
            item["context_mib"] = 0
        self.assertEqual(residency_peaks(self.value), (1792, 3584, 1536))


class ExactArithmeticTests(unittest.TestCase):
    def test_decimal_examples_and_cancellation_are_exact(self):
        cases = [
            (["0.10", "0.20"], "0.30"),
            (["1.25", "-0.25"], "1.00"),
            (["-1.01", "-2.02"], "-3.03"),
            (["1", "0.1", "-0.10"], "1.00"),
            (["-0", "-0.00"], "0.00"),
            ([], "0.00"),
        ]
        for values, expected in cases:
            with self.subTest(values=values):
                self.assertEqual(sum_amounts(values), expected)

    def test_scale_zero_and_six_preserve_declared_precision(self):
        self.assertEqual(sum_amounts(["2", "-5"], scale=0), "-3")
        self.assertEqual(sum_amounts([], scale=0), "0")
        self.assertEqual(sum_amounts(["0.000001", "-0.000002"], scale=6), "-0.000001")
        self.assertEqual(sum_amounts(["2"], scale=6), "2.000000")

    def test_randomized_sums_agree_with_independent_decimal_oracle(self):
        rng = random.Random(10921)
        with localcontext() as ctx:
            ctx.prec = 80
            for scale in range(7):
                for trial in range(35):
                    values = [format(Decimal(rng.randint(-1_000_000, 1_000_000)).scaleb(-scale), "f")
                              for _ in range(rng.randint(0, 24))]
                    expected = format(sum((Decimal(value) for value in values), Decimal(0)), f".{scale}f")
                    with self.subTest(scale=scale, trial=trial):
                        self.assertEqual(sum_amounts(values, scale=scale), expected)
                        self.assertEqual(sum_amounts(list(reversed(values)), scale=scale), expected)

    def test_signed_64_bit_input_boundaries_are_inclusive(self):
        self.assertEqual(sum_amounts(["92233720368547758.07"]), "92233720368547758.07")
        self.assertEqual(sum_amounts(["-92233720368547758.08"]), "-92233720368547758.08")
        self.assertEqual(sum_amounts(["9223372036854775807"], scale=0), "9223372036854775807")
        self.assertEqual(sum_amounts(["-9223372036854775808"], scale=0), "-9223372036854775808")

    def test_inputs_beyond_signed_64_bit_minor_units_are_rejected(self):
        for value in ["92233720368547758.08", "-92233720368547758.09"]:
            with self.subTest(value=value), self.assertRaises(SpecError):
                sum_amounts([value])

    def test_final_total_overflow_is_rejected(self):
        for values in [["92233720368547758.07", "0.01"], ["-92233720368547758.08", "-0.01"]]:
            with self.subTest(values=values), self.assertRaises(SpecError):
                sum_amounts(values)

    def test_balancing_inputs_do_not_lose_precision_or_depend_on_order(self):
        values = ["92233720368547758.07", "0.01", "-0.01"]
        self.assertEqual(sum_amounts(values), "92233720368547758.07")
        self.assertEqual(sum_amounts(list(reversed(values))), "92233720368547758.07")
        self.assertEqual(sum_amounts(["92233720368547758.07", "-92233720368547758.08"]), "-0.01")

    def test_excess_fraction_is_not_silently_rounded(self):
        for value in ["1.001", "1.005", "1.000", "-0.001"]:
            with self.subTest(value=value), self.assertRaisesRegex(SpecError, "rounding"):
                sum_amounts([value])
        with self.assertRaises(SpecError):
            sum_amounts(["1.0"], scale=0)

    def test_rejects_locale_ambiguity_exponents_and_noncanonical_numbers(self):
        invalid = ["", " ", "1,00", "1,000.00", "1.000,00", " 1.00", "1.00 ", "+1.00",
                   "01.00", "00", ".50", "1.", "1e2", "NaN", "Infinity", "-Infinity",
                   "−1.00", "١.٠٠", "1_000", "1.00\n", "1\x00", "-", "9" * 65]
        for value in invalid:
            with self.subTest(value=value), self.assertRaises(SpecError):
                sum_amounts([value])

    def test_float_boolean_and_other_nonstring_amounts_are_rejected(self):
        for value in [0.1, float("nan"), float("inf"), 1, True, None, [], {}, Decimal("1.00")]:
            with self.subTest(value=repr(value)), self.assertRaises(SpecError):
                sum_amounts([value])

    def test_amount_collection_must_be_an_array(self):
        for value in [None, "1.00", ("1.00",), {"amount": "1.00"}, 1]:
            with self.subTest(value=value), self.assertRaises(SpecError):
                sum_amounts(value)

    def test_scale_is_a_bounded_integer(self):
        for scale in [None, True, False, -1, 7, 1.0, "2", []]:
            with self.subTest(scale=scale), self.assertRaises(SpecError):
                sum_amounts(["1"], scale=scale)

    def test_reference_row_limit_is_inclusive_and_bounded(self):
        self.assertEqual(sum_amounts(["0"] * 100000), "0.00")
        with self.assertRaises(SpecError):
            sum_amounts(["0"] * 100001)

    def test_input_list_is_not_modified(self):
        values = ["2.10", "-0.05"]
        before = list(values)
        sum_amounts(values)
        self.assertEqual(values, before)


class MailStateTests(unittest.TestCase):
    ALLOWED = [
        ("DRAFT", "authorize", "APPROVED"),
        ("DRAFT", "cancel", "CANCELLED"),
        ("APPROVED", "start_submission", "SENDING"),
        ("APPROVED", "cancel", "CANCELLED"),
        ("SENDING", "server_accepts", "ACCEPTED"),
        ("SENDING", "proven_pre_submission_failure", "APPROVED"),
        ("SENDING", "definitive_rejection", "FAILED"),
        ("SENDING", "outcome_uncertain", "UNKNOWN"),
        ("UNKNOWN", "operator_confirms_accepted", "ACCEPTED"),
        ("UNKNOWN", "operator_requests_new_draft", "DRAFT"),
    ]

    def test_all_specified_transitions(self):
        for state, event, expected in self.ALLOWED:
            with self.subTest(state=state, event=event):
                self.assertEqual(mail_transition(state, event), expected)

    def test_every_other_known_state_event_pair_is_rejected(self):
        states = {"DRAFT", "APPROVED", "SENDING", "ACCEPTED", "FAILED", "CANCELLED", "UNKNOWN"}
        events = {event for _, event, _ in self.ALLOWED}
        allowed_pairs = {(state, event) for state, event, _ in self.ALLOWED}
        for state in sorted(states):
            for event in sorted(events):
                if (state, event) not in allowed_pairs:
                    with self.subTest(state=state, event=event), self.assertRaises(SpecError):
                        mail_transition(state, event)

    def test_unknown_cannot_automatically_retry_or_claim_success(self):
        for event in ["retry", "start_submission", "authorize", "server_accepts", "proven_pre_submission_failure", "cancel"]:
            with self.subTest(event=event), self.assertRaises(SpecError):
                mail_transition("UNKNOWN", event)

    def test_proved_presubmission_failure_preserves_approved_operation_state(self):
        state = mail_transition("DRAFT", "authorize")
        state = mail_transition(state, "start_submission")
        state = mail_transition(state, "proven_pre_submission_failure")
        self.assertEqual(state, "APPROVED")
        state = mail_transition(state, "start_submission")
        self.assertEqual(mail_transition(state, "server_accepts"), "ACCEPTED")

    def test_operator_requested_new_draft_still_needs_authorization(self):
        state = mail_transition("UNKNOWN", "operator_requests_new_draft")
        self.assertEqual(state, "DRAFT")
        with self.assertRaises(SpecError):
            mail_transition(state, "start_submission")

    def test_malformed_or_unhashable_inputs_are_contract_errors(self):
        for state, event in [([], "authorize"), ("DRAFT", {}), (None, "authorize"),
                             ("DRAFT", None), ("made-up", "authorize"), ("DRAFT", "made-up")]:
            with self.subTest(state=state, event=event), self.assertRaises(SpecError):
                mail_transition(state, event)

    def test_server_acceptance_is_not_delivery(self):
        self.assertEqual(mail_transition("SENDING", "server_accepts"), "ACCEPTED")
        with self.assertRaises(SpecError):
            mail_transition("ACCEPTED", "delivered")


class CanonicalDigestTests(unittest.TestCase):
    def test_known_encoding_vector_and_utf8(self):
        value = {"z": [2, 1], "a": "México"}
        expected_payload = '{"a":"México","z":[2,1]}'.encode("utf-8")
        self.assertEqual(canonical_digest(value), sha256(expected_payload).hexdigest())
        self.assertEqual(len(canonical_digest(value)), 64)

    def test_nested_object_order_is_stable(self):
        first = {"recipients": ["a@example.invalid"], "body": {"text": "hello", "language": "en"}}
        second = {"body": {"language": "en", "text": "hello"}, "recipients": ["a@example.invalid"]}
        self.assertEqual(canonical_digest(first), canonical_digest(second))

    def test_operation_fields_and_list_order_change_digest(self):
        original = {"operation": "send-1", "to": ["a@example.invalid", "b@example.invalid"],
                    "body": "approved", "attachments": [{"sha256": "a" * 64}]}
        changes = [
            ("operation", "send-2"),
            ("to", ["b@example.invalid", "a@example.invalid"]),
            ("body", "changed"),
            ("attachments", [{"sha256": "b" * 64}]),
        ]
        for key, changed in changes:
            altered = deepcopy(original)
            altered[key] = changed
            with self.subTest(key=key):
                self.assertNotEqual(canonical_digest(original), canonical_digest(altered))

    def test_json_scalar_types_have_distinct_digests(self):
        values = [None, False, True, 0, 1, "1", [], {}]
        self.assertEqual(len({canonical_digest(value) for value in values}), len(values))

    def test_nonfinite_numbers_are_rejected_at_every_nesting_level(self):
        for number in [float("nan"), float("inf"), float("-inf")]:
            for value in [number, [number], {"nested": {"amount": number}}]:
                with self.subTest(value=repr(value)), self.assertRaises(ValueError):
                    canonical_digest(value)

    def test_non_json_objects_are_rejected(self):
        for value in [object(), {1, 2}, b"bytes", Decimal("0.1")]:
            with self.subTest(value=repr(value)), self.assertRaises(TypeError):
                canonical_digest(value)

    def test_digest_does_not_modify_input(self):
        value = {"b": [3, {"c": 2, "a": 1}], "a": True}
        before = deepcopy(value)
        canonical_digest(value)
        self.assertEqual(value, before)


if __name__ == "__main__":
    unittest.main()
