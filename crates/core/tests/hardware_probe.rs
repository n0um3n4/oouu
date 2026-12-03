#[test]
fn prints_local_observations_as_json() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_hardware_probe"))
        .output()
        .unwrap();
    assert!(output.status.success());
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["os"], std::env::consts::OS);
    assert_eq!(result["architecture"], std::env::consts::ARCH);
    assert!(result["memory"]["visible_cgroup"]["status"].is_string());
}
