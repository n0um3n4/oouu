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
fn spending_reconciles_signed_amounts_and_overlapping_exports() {
    let output = Command::new(DRIVER)
        .arg("monthly-spending")
        .output()
        .unwrap();
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["sources"].as_array().unwrap().len(), 2);
    let months = &report["result"]["months"];
    assert_eq!(months[0]["net_minor"], "52010");
    assert_eq!(months[1]["net_minor"], "13040");
    assert_eq!(months[1]["change"]["minor"], "-38970");
    assert_eq!(months[2]["currency"], "USD");
    assert_eq!(months[2]["net_minor"], "999");
    let review = &report["result"]["review"];
    assert_eq!(review[0]["reason"], "missing_category");
    assert_eq!(review[1]["reason"], "conflicting_exports");
    assert_eq!(review[2]["reason"], "overlapping_export");
    assert_eq!(review[2]["sources"][1]["line"], 2);
}

#[test]
fn family_week_shows_conflicts_and_leaves_unspecified_times_open() {
    let output = Command::new(DRIVER).arg("family-week").output().unwrap();
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let agenda = &report["result"]["agenda"];
    assert_eq!(agenda[0]["event"], "Choir rehearsal");
    assert_eq!(agenda[0]["source"]["line"], 3);
    assert_eq!(agenda[4]["needs_time_confirmation"], true);
    assert_eq!(agenda[4]["start"], Value::Null);
    assert_eq!(report["result"]["conflicts"], serde_json::json!([[1, 2]]));
}

#[test]
fn returns_lists_sourced_deadlines_and_marks_unknown_policies() {
    let output = Command::new(DRIVER)
        .arg("returns-and-warranties")
        .output()
        .unwrap();
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"]["as_of"], "2026-12-20");
    let items = &report["result"]["items"];
    assert_eq!(items[0]["return"]["through"], "2026-12-31");
    assert_eq!(items[0]["warranty"]["status"], "open");
    assert_eq!(items[1]["return"]["status"], "expired");
    assert_eq!(items[2]["return"]["status"], "needs_confirmation");
    assert_eq!(items[2]["receipt_source"]["line"], 4);
    assert_eq!(items[2]["policy_source"], Value::Null);
}

#[test]
fn application_draft_uses_each_grounded_fact_once() {
    let output = Command::new(DRIVER)
        .arg("job-application")
        .output()
        .unwrap();
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let application = &report["result"];
    assert_eq!(application["matched"].as_array().unwrap().len(), 3);
    assert_eq!(application["matched"][0]["fact"]["id"], "community-shifts");
    assert_eq!(
        application["requirements_to_review"][0],
        "Hold a first-aid certificate"
    );
    let draft = application["draft"].as_str().unwrap();
    assert_eq!(
        draft.matches("I scheduled weekly volunteer shifts").count(),
        1
    );
    assert!(!draft.contains("certificate"));
}

#[test]
fn meal_plan_uses_leftovers_and_combines_only_missing_quantities() {
    let output = Command::new(DRIVER)
        .arg("pantry-meal-plan")
        .output()
        .unwrap();
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let plan = &report["result"];
    assert_eq!(plan["meals"].as_array().unwrap().len(), 7);
    assert_eq!(plan["meals"][0]["meal"], "Leftover rice and vegetables");
    let shopping = plan["shopping_list"].as_array().unwrap();
    assert_eq!(
        shopping.iter().find(|row| row["item"] == "salsa").unwrap()["quantity"],
        2
    );
    assert_eq!(
        shopping
            .iter()
            .find(|row| row["item"] == "tortillas")
            .unwrap()["quantity"],
        4
    );
    assert!(shopping.iter().all(|row| row["item"] != "leftover rice"));
}

#[test]
fn volunteer_roster_holds_double_bookings_for_review() {
    let output = Command::new(DRIVER)
        .arg("volunteer-roster")
        .output()
        .unwrap();
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let result = &report["result"];
    assert_eq!(
        result["roster"][1]["volunteers"],
        serde_json::json!(["Beto"])
    );
    assert_eq!(result["roster"][2]["unfilled"], 1);
    assert_eq!(result["roster"][0]["unfilled"], 0);
    assert_eq!(result["review"][0]["reason"], "duplicate_signup");
    assert_eq!(result["review"][1]["reason"], "unknown_shift");
    assert_eq!(result["review"][2]["lines"], serde_json::json!([2, 3]));
    assert!(
        result["reminder_draft"]
            .as_str()
            .unwrap()
            .contains("Welcome desk needs 1 more")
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
    let templates: Vec<_> = reports
        .iter()
        .map(|report| report["template"].as_str().unwrap())
        .collect();
    assert_eq!(
        templates,
        [
            "repair-quotes",
            "monthly-spending",
            "family-week",
            "returns-and-warranties",
            "job-application",
            "pantry-meal-plan",
            "volunteer-roster",
        ]
    );
    for report in reports {
        assert_eq!(
            report["stages"],
            serde_json::json!(["demo.read", "demo.verify", "demo.present"])
        );
        let sources = report["sources"].as_array().unwrap();
        assert!(!sources.is_empty());
        for source in sources {
            assert_eq!(source["sha256"].as_str().unwrap().len(), 64);
        }
    }
    for arguments in [&["unknown"][..], &["--all", "extra"]] {
        let bad = Command::new(DRIVER).args(arguments).output().unwrap();
        assert!(!bad.status.success());
        assert!(bad.stdout.is_empty());
    }
}
