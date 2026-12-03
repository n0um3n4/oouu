use oouu_core::fixture::compile_json;
use oouu_core::tool_run::{AdmissionError, RunState, ToolPlan};

const DETERMINISTIC: &[u8] =
    include_bytes!("../../../examples/spreadsheet_report_deterministic.json");
const AGENT_PLAN: &[u8] = include_bytes!("../../../examples/spreadsheet_report_draft.json");
const EMAIL_PLAN: &[u8] = include_bytes!("../../../examples/spreadsheet_report_email.json");

const TOOLS: &[&str] = &[
    "files.select_fixture",
    "tables.summarize_fixture",
    "reports.preview_fixture",
];

#[test]
fn runs_admitted_steps_in_dependency_order_and_preserves_arguments() {
    let fixture = compile_json(DETERMINISTIC).unwrap();
    let mut state = ToolPlan::admit(&fixture, TOOLS).unwrap().start();
    let mut observed = Vec::new();
    while let RunState::Ready(ready) = state {
        let call = ready.call();
        observed.push((
            call.step.as_str(),
            call.tool,
            call.inputs.get("name").cloned(),
        ));
        state = ready.record_success();
    }

    assert!(matches!(state, RunState::Succeeded));
    assert_eq!(
        observed,
        [
            (
                "select",
                "files.select_fixture",
                Some("sales.fixture.csv".into())
            ),
            ("summarize", "tables.summarize_fixture", None),
            ("preview", "reports.preview_fixture", None),
        ]
    );
}

#[test]
fn a_failed_step_exposes_no_more_work() {
    let fixture = compile_json(DETERMINISTIC).unwrap();
    let RunState::Ready(first) = ToolPlan::admit(&fixture, TOOLS).unwrap().start() else {
        panic!("expected the source selection step");
    };
    let RunState::Ready(second) = first.record_success() else {
        panic!("expected the summarization step");
    };
    assert!(matches!(second.record_failure(), RunState::Failed { step }
        if step.as_str() == "summarize"));
}

#[test]
fn rejects_ineligible_plans_before_exposing_any_work() {
    let fixture = compile_json(DETERMINISTIC).unwrap();
    assert!(matches!(
        ToolPlan::admit(&fixture, &TOOLS[..2]),
        Err(AdmissionError::ToolNotAllowed(step)) if step.as_str() == "preview"
    ));
    let with_agent = compile_json(AGENT_PLAN).unwrap();
    assert!(matches!(
        ToolPlan::admit(&with_agent, &["files.discover", "sheets.inspect"]),
        Err(AdmissionError::UnsupportedStep(step)) if step.as_str() == "map-columns"
    ));
    let with_email = compile_json(EMAIL_PLAN).unwrap();
    assert!(matches!(
        ToolPlan::admit(&with_email, TOOLS),
        Err(AdmissionError::RequiresStrictOffline)
    ));
}
