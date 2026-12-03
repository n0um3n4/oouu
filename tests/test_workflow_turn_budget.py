"""Verify how a static workflow reserves turns across its agent nodes."""

import unittest

from tools.spec_harness import SpecError, validate_workflow


class WorkflowTurnBudgetTests(unittest.TestCase):
    def test_workflow_reserves_turns_across_parallel_and_sequential_agents(self) -> None:
        finder = {
            "id": "finder",
            "kind": "agent",
            "depends_on": [],
            "role": "finder",
            "model_profile": "fixture",
            "max_turns": 2,
        }
        writer = dict(finder, id="writer", role="writer", max_turns=3)
        render = {
            "id": "render",
            "kind": "tool",
            "depends_on": ["writer"],
            "tool": "reports.render",
        }
        workflow = {
            "schema_version": 1,
            "id": "report",
            "network_mode": "strict_offline",
            "limits": {"max_agent_turns": 5, "timeout_seconds": 60},
            "nodes": [finder, writer, render],
        }
        for dependencies in ([], ["finder"]):
            with self.subTest(dependencies=dependencies):
                writer["depends_on"] = dependencies
                workflow["limits"]["max_agent_turns"] = 5
                self.assertEqual(validate_workflow(workflow), ("finder", "writer", "render"))
                workflow["limits"]["max_agent_turns"] = 4
                with self.assertRaisesRegex(SpecError, "combined agent turn limits"):
                    validate_workflow(workflow)
