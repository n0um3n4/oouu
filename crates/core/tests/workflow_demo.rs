use std::process::Command;

use serde_json::Value;

const DRIVER: &str = env!("CARGO_BIN_EXE_workflow_demo");

#[test]
fn quote_comparison_preserves_evidence_and_surfaces_questions() {
    let output = Command::new(DRIVER).arg("repair-quotes").output().unwrap();
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report["stages"],
        serde_json::json!(["demo.read", "demo.verify", "demo.present"])
    );
    let review = &report["result"];
    assert_eq!(review["quotes"][0]["total_minor"], "696000");
    assert_eq!(review["quotes"][1]["disposal"], Value::Null);
    assert_eq!(
        review["quotes"][1]["source_lines"],
        serde_json::json!([9, 14])
    );
    assert_eq!(review["questions"].as_array().unwrap().len(), 3);
    assert_eq!(
        review["questions"][0],
        "Cedar Repair — is disposal included?"
    );
    assert_eq!(
        review["questions"][1],
        "Juniper Repair — can you confirm the listed total?"
    );
}

#[test]
fn command_lists_runs_and_rejects_unknown_templates() {
    let list = Command::new(DRIVER).output().unwrap();
    assert!(
        String::from_utf8(list.stdout)
            .unwrap()
            .contains("repair-quotes")
    );
    let all = Command::new(DRIVER).arg("--all").output().unwrap();
    assert!(all.status.success());
    let reports: Vec<Value> = serde_json::from_slice(&all.stdout).unwrap();
    assert!(
        reports
            .iter()
            .any(|report| report["template"] == "repair-quotes")
    );
    for arguments in [&["unknown"][..], &["--all", "extra"]] {
        let bad = Command::new(DRIVER).args(arguments).output().unwrap();
        assert!(!bad.status.success());
        assert!(bad.stdout.is_empty());
    }
}
