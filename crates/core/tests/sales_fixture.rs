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

#[test]
fn stores_only_successful_previews_when_given_an_artifact_directory() {
    let directory = tempfile::tempdir().unwrap();
    let failed = Command::new(DRIVER)
        .arg("/usr/bin/false")
        .arg(directory.path())
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);

    let mut previews = Vec::new();
    for _ in 0..2 {
        let result = Command::new(DRIVER)
            .arg("/usr/bin/python3")
            .arg(directory.path())
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        previews.push(result.stdout);
    }
    let entries: Vec<_> = std::fs::read_dir(directory.path())
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(std::fs::read(entries[0].path()).unwrap(), previews[0]);
    assert_eq!(previews[0], previews[1]);
}

#[test]
fn replays_the_saved_preview_in_a_new_process_and_rejects_tampering() {
    let directory = tempfile::tempdir().unwrap();
    let preview = Command::new(DRIVER)
        .arg("/usr/bin/python3")
        .arg(directory.path())
        .output()
        .unwrap();
    assert!(preview.status.success());
    let saved = std::fs::read_dir(directory.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let digest = saved.file_stem().unwrap();
    let replay = || {
        Command::new(DRIVER)
            .arg("replay")
            .arg(directory.path())
            .arg(digest)
            .output()
            .unwrap()
    };
    let reopened = replay();
    assert!(
        reopened.status.success(),
        "{}",
        String::from_utf8_lossy(&reopened.stderr)
    );
    assert_eq!(reopened.stdout, preview.stdout);

    std::fs::write(&saved, b"corrupt preview").unwrap();
    let corrupt = replay();
    assert!(!corrupt.status.success());
    assert!(corrupt.stdout.is_empty());
    assert!(String::from_utf8_lossy(&corrupt.stderr).contains("do not match the address"));
}
