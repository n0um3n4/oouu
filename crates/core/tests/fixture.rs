use oouu_core::fixture::{FixtureNode, LoadError, MAX_FIXTURE_BYTES, compile_json};
use oouu_core::workflow::{CompileError, StepKind};
use serde_json::{Value, json};

const DRAFT: &[u8] = include_bytes!("../../../examples/spreadsheet_report_draft.json");
const EMAIL: &[u8] = include_bytes!("../../../examples/spreadsheet_report_email.json");

fn changed(source: &[u8], change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut value = serde_json::from_slice(source).unwrap();
    change(&mut value);
    serde_json::to_vec(&value).unwrap()
}

#[test]
fn compiles_the_checked_in_draft_and_email_fixtures() {
    let draft = compile_json(DRAFT).unwrap();
    assert_eq!(draft.id(), "spreadsheet-report-draft");
    assert_eq!(draft.plan().ordered_steps().len(), 7);
    assert!(matches!(&draft.fixture_nodes()[0],
        FixtureNode::Tool { tool, inputs, .. }
        if tool == "files.discover" && inputs["source_grant"] == "user_selected_imports"
    ));

    let email = compile_json(EMAIL).unwrap();
    assert_eq!(
        email.plan().ordered_steps().last().unwrap().kind,
        StepKind::EmailConnector
    );
}

#[test]
fn rejects_malformed_oversized_or_unsupported_documents() {
    assert!(matches!(compile_json(b"{"), Err(LoadError::Json(_))));
    let mut padded = DRAFT.to_vec();
    padded.resize(MAX_FIXTURE_BYTES, b' ');
    assert!(compile_json(&padded).is_ok());
    padded.push(b' ');
    assert!(matches!(compile_json(&padded), Err(LoadError::TooLarge)));
    let version = changed(DRAFT, |value| value["schema_version"] = json!(2));
    assert!(matches!(
        compile_json(&version),
        Err(LoadError::UnsupportedVersion(2))
    ));
    let unknown = changed(DRAFT, |value| value["nodes"][0]["role"] = json!("writer"));
    assert!(matches!(compile_json(&unknown), Err(LoadError::Json(_))));
}

#[test]
fn rejects_invalid_tools_and_reuses_the_typed_compiler_checks() {
    for (source, index, tool) in [(DRAFT, 0, "email.send"), (EMAIL, 8, "http.post")] {
        let invalid = changed(source, |value| value["nodes"][index]["tool"] = json!(tool));
        assert!(matches!(
            compile_json(&invalid),
            Err(LoadError::InvalidTool(_))
        ));
    }
    let offline = changed(EMAIL, |value| {
        value["network_mode"] = json!("strict_offline")
    });
    assert!(matches!(
        compile_json(&offline),
        Err(LoadError::Compile(CompileError::OfflineConnector(_)))
    ));
    let bad_id = changed(DRAFT, |value| value["nodes"][0]["id"] = json!("_invalid"));
    assert!(matches!(
        compile_json(&bad_id),
        Err(LoadError::Compile(CompileError::InvalidStepId))
    ));
}
