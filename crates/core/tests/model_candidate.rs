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

#[test]
fn selects_only_pinned_profiles_for_inspection_and_verification() {
    let driver = env!("CARGO_BIN_EXE_model_candidate");
    let small = "qwen2.5-0.5b-q4-k-m";
    let reference = "qwen2.5-1.5b-q4-k-m";
    for (profile, name, size) in [
        (small, "qwen2.5-0.5b-instruct-q4-k-m", 491_400_032),
        (reference, "qwen2.5-1.5b-instruct-q4-k-m", 1_117_320_736),
    ] {
        let report = Command::new(driver)
            .args(["--candidate", profile])
            .output()
            .unwrap();
        assert!(report.status.success());
        let report: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
        assert_eq!(report["id"], name);
        assert_eq!(report["size_bytes"], size);
        assert_eq!(report["qualification"], "candidate");

        for args in [
            ["--verify", "--candidate", profile],
            ["--candidate", profile, "--verify"],
        ] {
            let empty = Command::new(driver)
                .args(args)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            assert!(!empty.status.success());
            assert!(empty.stdout.is_empty());
            assert!(String::from_utf8_lossy(&empty.stderr).contains(&format!("{size} bytes")));
        }
    }
    for args in [
        vec!["--candidate"],
        vec!["--candidate", "unlisted"],
        vec!["--candidate", small, "--candidate", reference],
        vec!["--verify", "--verify"],
    ] {
        let invalid = Command::new(driver)
            .args(args)
            .stdout(Stdio::piped())
            .output()
            .unwrap();
        assert!(!invalid.status.success());
        assert!(invalid.stdout.is_empty());
    }
}
