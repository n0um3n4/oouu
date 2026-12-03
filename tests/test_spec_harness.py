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
