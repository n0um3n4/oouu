use std::collections::BTreeMap;
use std::io;

use oouu_core::oouu::{Compiled, InputFile, PortType, RunError};
use oouu_core::sales_summary::{SalesFormat, SalesSummary};
use serde_json::json;

const SALES: &str = include_str!("../../../examples/oouu/sales-to-email.oouu");
const POSITIVE: &str = include_str!("../../../examples/oouu/positive-sales.oouu");
const CSV: &[u8] = include_bytes!("../../../examples/sales-previous.fixture.csv");
const MAPPED: &[u8] = include_bytes!("../../../examples/sales-mapped.fixture.csv");

fn files(kind: PortType, source: &[u8]) -> BTreeMap<String, InputFile> {
    BTreeMap::from([(
        "orders".into(),
        InputFile::new(kind, source.into()).unwrap(),
    )])
}

fn no_xlsx(_: &[u8]) -> io::Result<SalesSummary> {
    panic!("CSV execution must stay on the CSV path")
}

#[test]
fn validates_both_representations_and_runs_the_same_declared_steps() {
    for (source, csv) in [(SALES, CSV), (POSITIVE, CSV), (SALES, MAPPED)] {
        let plan = Compiled::parse(source).unwrap();
        let canonical = plan.source();
        let graph = serde_json::from_value::<oouu_core::oouu::Graph>(json!(plan.graph())).unwrap();
        assert_eq!(graph.compile().unwrap().source(), canonical);
        assert_eq!(Compiled::parse(&canonical).unwrap().source(), canonical);
        let mut steps = Vec::new();
        let outcome = plan
            .admit(files(PortType::Csv, csv))
            .unwrap()
            .execute(no_xlsx, |step, _| {
                steps.push(step.to_owned());
                true
            })
            .unwrap();
        assert_eq!(steps.len(), 3);
        assert!(
            outcome
                .iter()
                .any(|value| value.text.contains(if csv == MAPPED {
                    "MXN 0.09"
                } else {
                    "MXN 3.50"
                }))
        );
        assert_eq!(
            outcome
                .iter()
                .any(|value| value.text.starts_with("Subject:")),
            source == SALES
        );
    }
}

#[test]
fn reports_source_errors_and_rejects_invalid_graph_connections() {
    for (source, expected) in [
        (SALES.replace("oouu 1", "oouu 2"), "oouu 1"),
        (
            SALES.replace("workflow sales-to-email\n", ""),
            "workflow a name",
        ),
        (
            SALES.replace("input orders: csv", "input orders: text"),
            "supported file type",
        ),
        (
            SALES.replace("sales.summarize", "shell.run"),
            "task palette",
        ),
        (
            SALES.replace("file: orders)", "file: orders"),
            "parenthesis",
        ),
        (SALES.replace("file: orders", "file"), "incomplete"),
        (
            SALES.replace("file: orders", "input: orders"),
            "Connect file",
        ),
        (
            SALES.replace("file: orders", "file: report.text"),
            "different input",
        ),
        (
            SALES.replace("file: orders", "file: missing"),
            "unknown source",
        ),
        (
            SALES.replace("step draft", "step sales"),
            "used more than once",
        ),
        (
            SALES.replace("output email-draft", "output report"),
            "different name",
        ),
        (
            SALES.replace(
                "output report = report.text",
                "output report = sales.summary",
            ),
            "text result",
        ),
        (
            SALES.replace("input orders: csv", "for orders in file"),
            "input, step",
        ),
        (
            SALES.replace("workflow sales-to-email", "workflow no spaces"),
            "lowercase",
        ),
        (SALES.repeat(150), "too long"),
        (
            POSITIVE.replace("rows: all-sales.rows", "rows: positive.rows"),
            "loops back",
        ),
        ("oouu 1\nworkflow no-steps".into(), "1 to 32 steps"),
    ] {
        let diagnostic = Compiled::parse(&source).unwrap_err();
        assert!(diagnostic.to_string().contains(expected), "{diagnostic}");
    }
    let mut graph = Compiled::parse(SALES).unwrap().graph().clone();
    graph.inputs[0].kind = PortType::Text;
    assert!(graph.compile().is_err());
}

#[test]
fn binds_files_before_execution_and_preserves_exact_or_empty_filtered_results() {
    for (kind, source) in [(PortType::Summary, CSV), (PortType::Csv, &[][..])] {
        assert!(InputFile::new(kind, source.into()).is_err());
    }
    assert!(
        Compiled::parse(SALES)
            .unwrap()
            .admit(BTreeMap::new())
            .is_err()
    );
    assert!(
        Compiled::parse(SALES)
            .unwrap()
            .admit(files(PortType::Xlsx, CSV))
            .is_err()
    );
    let filtered = b"order_id,currency,amount\n1,MXN,-2.35\n2,MXN,0\n";
    let plan = Compiled::parse(POSITIVE)
        .unwrap()
        .admit(files(PortType::Csv, filtered))
        .unwrap();
    let output = plan.execute(no_xlsx, |_, _| true).unwrap();
    assert!(
        output[0]
            .text
            .contains("MXN 0.00\nSales included: 0\nCSV lines: None")
    );
    assert!(matches!(
        Compiled::parse(SALES)
            .unwrap()
            .admit(files(PortType::Csv, CSV))
            .unwrap()
            .execute(no_xlsx, |_, _| false),
        Err(RunError::Cancelled),
    ));
    for invalid in [
        &b"unrecognized,cur,amt\n1,MXN,2\n"[..],
        &b"order_id,currency,amount\n"[..],
        &b"order_id,currency,amount\n1,MXN,92233720368547758.07\n2,MXN,0.01\n"[..],
    ] {
        assert!(matches!(
            Compiled::parse(SALES)
                .unwrap()
                .admit(files(PortType::Csv, invalid))
                .unwrap()
                .execute(no_xlsx, |_, _| true),
            Err(RunError::Step { .. }),
        ));
    }
}

#[test]
fn reads_xlsx_only_through_the_qualified_worker_interface() {
    let source = SALES.replace("input orders: csv", "input orders: xlsx");
    let plan = Compiled::parse(&source)
        .unwrap()
        .admit(files(PortType::Xlsx, b"fixture"))
        .unwrap();
    let output = plan
        .execute(
            |bytes| {
                assert_eq!(bytes, b"fixture");
                let digest = oouu_core::artifact::ArtifactId::of(bytes);
                let response = json!({
                    "source_sha256": digest.to_string(), "worksheet": "Sales",
                    "source_rows": [2], "xlsx_contract": "synthetic-sales-xlsx-v1",
                    "rows": 1, "currency": "MXN", "total": "15.95",
                });
                SalesSummary::for_snapshot(
                    SalesFormat::Xlsx,
                    bytes,
                    response.to_string().as_bytes(),
                )
            },
            |_, _| true,
        )
        .unwrap();
    assert!(output[0].text.contains("MXN 15.95"));
}
#[test]
fn configured_spending_workflow_checks_a_selected_file_and_preserves_its_columns() {
    let source = include_str!("../../../examples/oouu/check-spending.oouu");
    let file = include_bytes!("../../../examples/spending.fixture.csv");
    let workflow = Compiled::parse(source).unwrap();
    let restored = Compiled::parse(&workflow.source()).unwrap();
    assert_eq!(workflow.graph(), restored.graph());
    let files = BTreeMap::from([(
        "statement".into(),
        InputFile::new(PortType::Csv, file.to_vec()).unwrap(),
    )]);
    let result = restored
        .admit(files)
        .unwrap()
        .execute(|_| panic!("CSV workflow used XLSX reader"), |_, _| true)
        .unwrap();
    assert!(
        result[0]
            .text
            .contains("Money out 195.75  Money in 20.00  Net out 175.75")
    );
    assert!(
        result[0]
            .text
            .contains("Line 2  2026-11-07  150.50  Weekend market")
    );
    for invalid in [
        source.replace("spending.review", "sales.summarize"),
        source.replace("configure review =", "configure other ="),
        source.replace("\"amount\":\"Amount\"", "\"amount\":\"Date\""),
        source.replace("\"amount\":\"Amount\"", "\"amount\":false"),
        source.replace(
            "output spending-report",
            &format!("{}\noutput spending-report", source.lines().nth(4).unwrap()),
        ),
    ] {
        assert!(Compiled::parse(&invalid).is_err(), "{invalid}");
    }
}
#[test]
fn family_workflow_checks_both_types_and_preserves_calendar_evidence() {
    let source = include_str!("../../../examples/oouu/family-week.oouu");
    let compiled = Compiled::parse(source).unwrap();
    assert_eq!(
        Compiled::parse(&compiled.source()).unwrap().graph(),
        compiled.graph()
    );
    assert!(Compiled::parse(&source.replace("notes: notes", "notes: calendar")).is_err());
    assert!(Compiled::parse(&source.replace(", notes: notes", "")).is_err());
    assert!(Compiled::parse(&source.replace(", notes: notes", ", calendar: calendar")).is_err());
    let execute = |notes: &[u8]| {
        let files = BTreeMap::from([
            (
                "calendar".into(),
                InputFile::new(
                    PortType::Ics,
                    include_bytes!("../../../examples/family-calendar.fixture.ics").to_vec(),
                )
                .unwrap(),
            ),
            (
                "notes".into(),
                InputFile::new(PortType::Txt, notes.to_vec()).unwrap(),
            ),
        ]);
        Compiled::parse(source)
            .unwrap()
            .admit(files)
            .unwrap()
            .execute(|_| unreachable!(), |_, _| true)
    };
    let result = execute(include_bytes!("../../../examples/family-notes.fixture.txt")).unwrap();
    assert!(
        result[0]
            .text
            .contains("Soccer practice overlaps with Pick up library books")
    );
    assert!(
        result[0]
            .text
            .contains("Return the school form (notes line 2)")
    );
    assert!(execute(b"Friday | Unconfirmed date").is_err());
    assert!(execute(b"2026-12-11 | ").is_err());
}

#[test]
fn personal_file_templates_run_the_same_steps_as_their_samples() {
    fn run(source: &str, csvs: &[(&str, &[u8])]) -> String {
        let files = csvs
            .iter()
            .map(|(name, bytes)| {
                (
                    (*name).into(),
                    InputFile::new(PortType::Csv, bytes.to_vec()).unwrap(),
                )
            })
            .collect();
        Compiled::parse(source)
            .unwrap()
            .admit(files)
            .unwrap()
            .execute(|_| unreachable!(), |_, _| true)
            .unwrap()
            .remove(0)
            .text
    }
    assert!(
        run(
            include_str!("../../../examples/oouu/freelancer-friday.oouu"),
            &[
                (
                    "timesheet",
                    include_bytes!("../../../examples/timesheet.fixture.csv")
                ),
                (
                    "invoices",
                    include_bytes!("../../../examples/invoices.fixture.csv")
                ),
                (
                    "payments",
                    include_bytes!("../../../examples/payments.fixture.csv")
                ),
            ]
        )
        .contains("150.00 paid, 250.00 balance")
    );
    assert!(
        run(
            include_str!("../../../examples/oouu/bills.oouu"),
            &[(
                "bills",
                include_bytes!("../../../examples/bills.fixture.csv")
            )]
        )
        .contains("renews")
    );
    assert!(
        run(
            include_str!("../../../examples/oouu/home-maintenance.oouu"),
            &[(
                "service-log",
                include_bytes!("../../../examples/home-maintenance.fixture.csv")
            )]
        )
        .contains("Next service")
    );
    assert!(
        run(
            include_str!("../../../examples/oouu/pantry.oouu"),
            &[(
                "pantry",
                include_bytes!("../../../examples/pantry.fixture.csv")
            )]
        )
        .contains("Shopping list")
    );
    assert!(
        run(
            include_str!("../../../examples/oouu/returns.oouu"),
            &[
                (
                    "receipts",
                    include_bytes!("../../../examples/demos/purchase-receipts.csv")
                ),
                (
                    "policy",
                    include_bytes!("../../../examples/return-policy.fixture.csv")
                ),
            ]
        )
        .contains("Warranty through")
    );
}
