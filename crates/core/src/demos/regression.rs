use super::*;

fn sources<'a>(texts: &[&'a str]) -> Vec<Source<'a>> {
    texts
        .iter()
        .map(|text| Source {
            name: "synthetic",
            text,
        })
        .collect()
}

fn rejects<T: Task>(texts: &[&str], message: &str) {
    let error = run::<T>(&sources(texts), None).unwrap_err();
    assert!(error.to_string().contains(message), "{error}");
}

#[test]
fn quote_reader_rejects_ambiguous_fields_and_amounts() {
    let quote = CATALOG[0].inputs[0].text.split("\n\n").next().unwrap();
    rejects::<quotes::Quotes>(&[], "one pasted document");
    rejects::<quotes::Quotes>(&[""], "no provider");
    rejects::<quotes::Quotes>(&["Shop\nTotal 20"], "no label");
    rejects::<quotes::Quotes>(&["Shop\nTax: \nTotal: 9.00"], "blank or repeated");
    rejects::<quotes::Quotes>(&["Shop\nTax: 1.00\nTax: 2.00"], "blank or repeated");
    rejects::<quotes::Quotes>(&[&quote.replace("6960.00", "-1.00")], "nonnegative");
    rejects::<quotes::Quotes>(&[quote], "at least two quotes");
}

#[test]
fn fixed_decimals_reject_bad_tokens_and_values_outside_the_signed_range() {
    for invalid_amount in ["1", ".20", "x.20", "1.2", "1.xx", "92233720368547758.08"] {
        assert_eq!(money::cents(invalid_amount), None);
    }
    assert_eq!(money::cents("92233720368547758.07"), Some(i64::MAX));
    assert_eq!(money::cents("-92233720368547758.08"), Some(i64::MIN));
}

#[test]
fn spending_rejects_ambiguous_inputs_and_overflow() {
    const HEADER: &str = "transaction_id,date,merchant,category,currency,amount\n";
    rejects::<spending::Spending>(&["time,value"], "headers");
    for (row, message) in [
        (",2026-12-01,Shop,Other,USD,1.00", "transaction ID"),
        ("id,2026-12-01,,Other,USD,1.00", "merchant"),
        ("id,2026-12-01,Shop,Other,XYZ,1.00", "supported currency"),
        ("id,2026-02-29,Shop,Other,USD,1.00", "valid ISO date"),
        ("id,2026-12-01,Shop,Other,USD,1.0", "two-place decimal"),
        (
            "a,2026-12-01,Shop,Other,USD,92233720368547758.07\nb,2026-12-02,Shop,Other,USD,0.01",
            "total exceeds",
        ),
        (
            "a,2026-11-01,Shop,Other,USD,-92233720368547758.08\nb,2026-12-01,Shop,Other,USD,1.00",
            "change exceeds",
        ),
    ] {
        rejects::<spending::Spending>(&[&format!("{HEADER}{row}\n")], message);
    }
}

#[test]
fn agenda_rejects_missing_event_text_and_caps_conflict_work() {
    const HEADER: &str = "date,start,end,event\n";
    rejects::<family::FamilyWeek>(
        &[&format!("{HEADER}2026-12-01,10:00,11:00, ")],
        "blank event",
    );
    let crowded = "2026-12-01,10:00,11:00,Example\n".repeat(33);
    rejects::<family::FamilyWeek>(&[&format!("{HEADER}{crowded}")], "too many entries");
    rejects::<family::FamilyWeek>(
        &[&format!("{HEADER}2026-12-01,11:00,10:00,Example")],
        "end must be after",
    );
}

#[test]
fn repeated_or_future_receipts_do_not_create_unfounded_deadlines() {
    const POLICIES: &str = r#"{"as_of":"2026-12-01","shops":[]}"#;
    const RECEIPTS: &str = "id,shop,item,purchase_date\na,Example,Lamp,2026-11-28\n";
    rejects::<returns::Returns>(&[RECEIPTS], "policy snapshot");
    let policy =
        r#"{"shop":"Example","return_days":30,"warranty_days":null,"required_documents":[]}"#;
    let duplicate = format!(r#"{{"as_of":"2026-12-01","shops":[{policy},{policy}]}}"#);
    rejects::<returns::Returns>(&[RECEIPTS, &duplicate], "duplicate shop");
    let dated_later = RECEIPTS.replace("2026-11-28", "2026-12-02");
    rejects::<returns::Returns>(&[&dated_later, POLICIES], "dated after");
    let repeated = format!("{RECEIPTS}a,Example,Rug,2026-11-20\n");
    rejects::<returns::Returns>(&[&repeated, POLICIES], "duplicated");
}

#[test]
fn misleading_experience_records_cannot_supply_evidence_for_a_draft() {
    const ROLE: &str = r#"{"title":"Helper","organization":"Example","requirements":[]}"#;
    rejects::<job::Application>(&["[]"], "role description");
    for fact in [
        r#"{"id":" ","statement":"Helped","skills":[]}"#,
        r#"{"id":"fact","statement":" ","skills":[]}"#,
    ] {
        rejects::<job::Application>(&[&format!("[{fact}]"), ROLE], "IDs and text");
    }
    let fact = r#"{"id":"one","statement":"Helped","skills":[]}"#;
    rejects::<job::Application>(&[&format!("[{fact},{fact}]"), ROLE], "IDs and text");
}

#[test]
fn meal_plan_rejects_invalid_quantities_and_duplicate_needs() {
    rejects::<meals::MealPlan>(&["[]"], "meal choices");
    for invalid in [
        r#"[{"item":" ","unit":"cup","quantity":1}]"#,
        r#"[{"item":"rice","unit":"","quantity":1}]"#,
        r#"[{"item":"rice","unit":"cup","quantity":0}]"#,
    ] {
        rejects::<meals::MealPlan>(&[invalid, "[]"], "positive quantity");
    }
    let overflowing = r#"[{"item":"rice","unit":"cup","quantity":4294967295},
        {"item":"rice","unit":"cup","quantity":1}]"#;
    rejects::<meals::MealPlan>(&[overflowing, "[]"], "quantity overflow");
    rejects::<meals::MealPlan>(
        &["[]", r#"[{"day":"Monday","options":[]}]"#],
        "no meal choices",
    );
    let repeated = r#"[{"day":"Monday","options":[{"title":"Soup","ingredients":[]}]},
        {"day":"Monday","options":[]}]"#;
    rejects::<meals::MealPlan>(&["[]", repeated], "repeated day");
    let duplicate_ingredient = r#"[{"day":"Monday","options":[{"title":"Soup","ingredients":[
        {"item":"rice","unit":"cup","quantity":1},{"item":"rice","unit":"cup","quantity":2}]}]}]"#;
    rejects::<meals::MealPlan>(&["[]", duplicate_ingredient], "repeats an ingredient");
}

#[test]
fn volunteer_roster_checks_assignment_identity_and_capacity() {
    const HEADER: &str = "shift,title,date,start,end,places\n";
    const SHIFT: &str = "a,Setup,2026-12-01,08:00,09:00,1\n";
    const SIGNUPS: &str = "volunteer_id,name,shift\n";
    rejects::<volunteers::Volunteers>(&[HEADER], "shift and signup tables");
    let schedule = format!("{HEADER}{SHIFT}");
    let zero = schedule.replace(",1\n", ",0\n");
    rejects::<volunteers::Volunteers>(&[&zero, SIGNUPS], "positive capacity");
    let duplicated = format!("{schedule}{SHIFT}");
    rejects::<volunteers::Volunteers>(&[&duplicated, SIGNUPS], "unique ID");
    for row in [",Ari,a\n", "aa, ,a\n"] {
        rejects::<volunteers::Volunteers>(
            &[&schedule, &format!("{SIGNUPS}{row}")],
            "identify a volunteer",
        );
    }
    let oversized = "aa,Ari,a\n".repeat(65);
    rejects::<volunteers::Volunteers>(&[&schedule, &format!("{SIGNUPS}{oversized}")], "row limit");
    let filled = run::<volunteers::Volunteers>(
        &sources(&[&schedule, &format!("{SIGNUPS}aa,Ari,a\n")]),
        None,
    )
    .unwrap();
    assert_eq!(
        filled["reminder_draft"],
        "Please review the proposed roster."
    );
    let many_shifts = format!("{HEADER}{}", SHIFT.repeat(65));
    rejects::<volunteers::Volunteers>(&[&many_shifts, SIGNUPS], "row limit");
}
