use std::num::{NonZeroU8, NonZeroU32};

use oouu_core::workflow::{CompileError, NetworkMode, Step, StepId, StepKind, WorkflowV1};

fn id(value: &str) -> StepId {
    StepId::new(value).unwrap()
}

fn step(name: &str, kind: StepKind, dependencies: &[&str]) -> Step {
    Step {
        id: id(name),
        kind,
        dependencies: dependencies.iter().copied().map(id).collect(),
    }
}

fn workflow(steps: Vec<Step>) -> WorkflowV1 {
    WorkflowV1 {
        mode: NetworkMode::StrictOffline,
        max_agent_turns: NonZeroU8::new(4).unwrap(),
        timeout_seconds: NonZeroU32::new(60).unwrap(),
        steps,
    }
}

#[test]
fn compiles_a_draft_plan_in_stable_dependency_order() {
    let plan = workflow(vec![
        step("draft", StepKind::Tool, &["verify"]),
        step("verify", StepKind::Tool, &["select", "calculate"]),
        step("select", StepKind::Tool, &[]),
        step("calculate", StepKind::Tool, &["select"]),
        step("context", StepKind::Tool, &[]),
    ]);
    let compiled = plan.compile().unwrap();
    let order: Vec<_> = compiled
        .ordered_steps()
        .map(|step| step.id.as_str())
        .collect();
    assert_eq!(order, ["select", "context", "calculate", "verify", "draft"]);
}

#[test]
fn rejects_invalid_graph_shapes() {
    use CompileError::{Cycle, DuplicateDependency, DuplicateStep, UnknownDependency};
    use StepKind::Tool;
    let cases = [
        (
            vec![step("a", Tool, &[]), step("a", Tool, &[])],
            DuplicateStep(id("a")),
        ),
        (
            vec![step("a", Tool, &["missing"])],
            UnknownDependency(id("a"), id("missing")),
        ),
        (
            vec![step("a", Tool, &["b", "b"]), step("b", Tool, &[])],
            DuplicateDependency(id("a"), id("b")),
        ),
        (
            vec![
                step("a", Tool, &["b"]),
                step("b", Tool, &["a"]),
                step("ready", Tool, &[]),
            ],
            Cycle,
        ),
    ];
    for (steps, expected) in cases {
        assert_eq!(workflow(steps).compile().unwrap_err(), expected);
    }
}

#[test]
fn checks_workflow_limits_and_total_reserved_turns() {
    assert_eq!(
        workflow(vec![]).compile().unwrap_err(),
        CompileError::InvalidStepCount
    );
    let mut plan = workflow(
        (0..128)
            .map(|index| step(&format!("s{index}"), StepKind::Tool, &[]))
            .collect(),
    );
    plan.max_agent_turns = NonZeroU8::new(64).unwrap();
    plan.timeout_seconds = NonZeroU32::new(86_400).unwrap();
    assert_eq!(plan.compile().unwrap().ordered_steps().len(), 128);
    let steps = (0..129)
        .map(|index| step(&format!("s{index}"), StepKind::Tool, &[]))
        .collect();
    assert_eq!(
        workflow(steps).compile().unwrap_err(),
        CompileError::InvalidStepCount
    );
    for (turns, seconds) in [(65, 60), (4, 86_401)] {
        let mut plan = workflow(vec![step("a", StepKind::Tool, &[])]);
        plan.max_agent_turns = NonZeroU8::new(turns).unwrap();
        plan.timeout_seconds = NonZeroU32::new(seconds).unwrap();
        assert_eq!(plan.compile().unwrap_err(), CompileError::InvalidLimits);
    }

    let agent = StepKind::Agent {
        max_turns: NonZeroU8::new(2).unwrap(),
    };
    let steps = || vec![step("map", agent, &[]), step("draft", agent, &["map"])];
    assert!(workflow(steps()).compile().is_ok());
    let mut plan = workflow(steps());
    plan.max_agent_turns = NonZeroU8::new(3).unwrap();
    assert_eq!(
        plan.compile().unwrap_err(),
        CompileError::AgentTurnBudget(id("draft"))
    );
}

#[test]
fn email_requires_connector_mode_and_a_review_dependency() {
    use StepKind::{Approval, EmailConnector, Tool};
    let steps = |dependencies: &[&str]| {
        vec![
            step("review", Approval, &[]),
            step("render", Tool, &["review"]),
            step("other", Tool, &[]),
            step("submit", EmailConnector, dependencies),
        ]
    };
    assert_eq!(
        workflow(steps(&["render"])).compile().unwrap_err(),
        CompileError::OfflineConnector(id("submit")),
    );
    let mut plan = workflow(steps(&["other"]));
    plan.mode = NetworkMode::ConnectorsOnly;
    assert_eq!(
        plan.compile().unwrap_err(),
        CompileError::MissingApprovalAncestor(id("submit"))
    );

    let mut plan = workflow(steps(&["render", "other"]));
    plan.mode = NetworkMode::ConnectorsOnly;
    let compiled = plan.compile().unwrap();
    assert_eq!(
        compiled.ordered_steps().last().unwrap().id.as_str(),
        "submit"
    );
}
