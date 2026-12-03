use std::process::{Command, Stdio};

#[test]
fn exposes_the_pinned_candidate_and_rejects_a_missing_artifact() {
    let driver = env!("CARGO_BIN_EXE_model_candidate");
    let report = Command::new(driver).output().unwrap();
    assert!(report.status.success());
    let report: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
    assert_eq!(report["qualification"], "candidate");
    assert_eq!(report["size_bytes"], 491_400_032);
    assert_eq!(report["revision"].as_str().unwrap().len(), 40);

    let empty = Command::new(driver)
        .arg("--verify")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!empty.status.success());
    assert!(empty.stdout.is_empty());
    assert!(String::from_utf8_lossy(&empty.stderr).contains("byte length"));
    let bad_args = Command::new(driver).arg("--download").output().unwrap();
    assert!(!bad_args.status.success());
}
