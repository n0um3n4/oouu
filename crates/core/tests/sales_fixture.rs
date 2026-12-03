use std::process::Command;

use serde_json::Value;

const DRIVER: &str = env!("CARGO_BIN_EXE_sales_fixture");

#[test]
fn publishes_the_reviewed_preview_through_the_real_worker() {
    let expected: Value =
        serde_json::from_slice(include_bytes!("../../../quality/demo-result.json")).unwrap();
    let first = Command::new(DRIVER)
        .arg("/usr/bin/python3")
        .output()
        .unwrap();
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let actual: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(actual, expected);
    let second = Command::new(DRIVER)
        .arg("/usr/bin/python3")
        .output()
        .unwrap();
    assert!(second.status.success());
    assert_eq!(first.stdout, second.stdout);
}

#[test]
fn missing_arguments_and_worker_failures_do_not_publish() {
    let invalid = Command::new(DRIVER).output().unwrap();
    assert!(!invalid.status.success());
    assert!(invalid.stdout.is_empty());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("usage"));

    let failed = Command::new(DRIVER).arg("/usr/bin/false").output().unwrap();
    assert!(!failed.status.success());
    assert!(failed.stdout.is_empty());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("summarize"));
}
