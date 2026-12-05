//! Verify sales summaries before displaying or retaining them.

use std::io;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::artifact::ArtifactId;

mod csv_snapshot;
pub use csv_snapshot::SalesRows;

pub const MAX_SUMMARY_BYTES: usize = 64 * 1024;
pub const MAX_SNAPSHOT_BYTES: usize = 1024 * 1024;
const MAX_DATA_ROWS: usize = 1_000;
const CANONICAL_HEADER: [&str; 3] = ["order_id", "currency", "amount"];
// Three normalized aliases and their optional CSV quotes fit on one short line.
const MAX_HEADER_BYTES: usize = 128;
static SALES_HEADER_ALIASES: LazyLock<SourceColumns<Vec<String>>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../tools/sales-header-evidence-v1.json"))
        .expect("the bundled sales header policy must be valid")
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SalesFormat {
    Csv,
    Xlsx,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct SalesSummary(Report);

/// An unaddressed plain-text draft derived from a verified sales summary.
#[derive(Debug, Serialize)]
pub struct SalesEmailDraft {
    state: &'static str,
    subject: &'static str,
    body: String,
}

impl SalesEmailDraft {
    pub fn body(&self) -> &str {
        &self.body
    }
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
enum Report {
    Csv(CsvSummary),
    Xlsx(XlsxSummary),
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct CsvSummary {
    source_sha256: String,
    source_lines: Vec<usize>,
    csv_contract: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_columns: Option<SourceColumns<String>>,
    rows: usize,
    currency: String,
    total: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct SourceColumns<T> {
    order_id: T,
    currency: T,
    amount: T,
}

impl<T> SourceColumns<T> {
    fn fields(&self) -> [&T; 3] {
        [&self.order_id, &self.currency, &self.amount]
    }
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct XlsxSummary {
    source_sha256: String,
    worksheet: String,
    source_rows: Vec<usize>,
    xlsx_contract: String,
    rows: usize,
    currency: String,
    total: String,
}

struct SalesFacts<'a> {
    digest: &'a str,
    rows: usize,
    coordinates: &'a [usize],
    currency: &'a str,
    total: &'a str,
}

impl Report {
    fn facts(&self) -> SalesFacts<'_> {
        match self {
            Self::Csv(row) => SalesFacts {
                digest: &row.source_sha256,
                rows: row.rows,
                coordinates: &row.source_lines,
                currency: &row.currency,
                total: &row.total,
            },
            Self::Xlsx(row) => SalesFacts {
                digest: &row.source_sha256,
                rows: row.rows,
                coordinates: &row.source_rows,
                currency: &row.currency,
                total: &row.total,
            },
        }
    }
}

impl SalesSummary {
    pub fn summarize_csv(source: &[u8]) -> io::Result<Self> {
        SalesRows::read(source)?.summarize()
    }

    pub(crate) fn matches(&self, format: SalesFormat, source: ArtifactId) -> bool {
        let (expected, digest) = match &self.0 {
            Report::Csv(report) => (SalesFormat::Csv, &report.source_sha256),
            Report::Xlsx(report) => (SalesFormat::Xlsx, &report.source_sha256),
        };
        format == expected && digest == &source.to_string()
    }

    /// Verify a live worker response against the immutable selected bytes.
    pub fn for_snapshot(format: SalesFormat, source: &[u8], payload: &[u8]) -> io::Result<Self> {
        if source.is_empty() || source.len() > MAX_SNAPSHOT_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sales input requires a snapshot of up to 1 MiB",
            ));
        }
        let summary = Self::parse(format, ArtifactId::of(source), payload)?;
        if let Report::Csv(report) = &summary.0 {
            csv_snapshot::verify(source, report)?;
        }
        Ok(summary)
    }

    /// Verify the report fields and digest of a retained summary.
    pub fn parse(format: SalesFormat, source: ArtifactId, payload: &[u8]) -> io::Result<Self> {
        let invalid = |message| io::Error::new(io::ErrorKind::InvalidData, message);
        if payload.len() > MAX_SUMMARY_BYTES {
            return Err(invalid("sales worker summary exceeds 64 KiB"));
        }
        let report = match format {
            SalesFormat::Csv => {
                let report: CsvSummary = serde_json::from_slice(payload)
                    .map_err(|_| invalid("invalid CSV worker summary fields"))?;
                match (report.csv_contract.as_str(), &report.source_columns) {
                    ("synthetic-sales-csv-v1", None) => {}
                    ("synthetic-sales-csv-v2", Some(columns))
                        if columns
                            .fields()
                            .into_iter()
                            .zip(SALES_HEADER_ALIASES.fields())
                            .all(|(name, aliases)| aliases.contains(name)) => {}
                    _ => return Err(invalid("unsupported CSV summary contract or columns")),
                }
                Report::Csv(report)
            }
            SalesFormat::Xlsx => {
                let report: XlsxSummary = serde_json::from_slice(payload)
                    .map_err(|_| invalid("invalid XLSX worker summary fields"))?;
                if report.xlsx_contract != "synthetic-sales-xlsx-v1" || report.worksheet != "Sales"
                {
                    return Err(invalid("unsupported XLSX summary contract or worksheet"));
                }
                Report::Xlsx(report)
            }
        };
        let SalesFacts {
            digest,
            rows,
            coordinates,
            currency,
            total,
        } = report.facts();
        if digest != source.to_string() {
            return Err(invalid(
                "sales worker summary has the wrong snapshot digest",
            ));
        }
        if currency != "MXN"
            || !(1..=MAX_DATA_ROWS).contains(&rows)
            || !coordinates.iter().copied().eq(2..=rows + 1)
            || reported_cents(total).is_none()
        {
            return Err(invalid(
                "sales worker summary violates the sales table contract",
            ));
        }
        Ok(Self(report))
    }

    pub fn prepare_email_draft(&self) -> SalesEmailDraft {
        SalesEmailDraft {
            state: "DRAFT",
            subject: "Sales summary",
            body: self.render_text(),
        }
    }

    /// Render a verified summary and its source evidence as UTF-8 text.
    pub fn render_text(&self) -> String {
        let SalesFacts {
            digest,
            rows,
            currency,
            total,
            ..
        } = self.0.facts();
        // Verified coordinates are contiguous and start after the header.
        let positions = if rows == 1 {
            "2".to_owned()
        } else {
            format!("2-{}", rows + 1)
        };
        let (contract, location, headings) = match &self.0 {
            Report::Csv(row) => (
                &row.csv_contract,
                format!("CSV lines: {positions}\n"),
                row.source_columns
                    .as_ref()
                    .map_or(CANONICAL_HEADER, |columns| {
                        columns.fields().map(String::as_str)
                    }),
            ),
            Report::Xlsx(row) => (
                &row.xlsx_contract,
                format!(
                    "Worksheet: {}\nWorksheet rows: {positions}\n",
                    row.worksheet
                ),
                CANONICAL_HEADER,
            ),
        };
        let [order_id, currency_column, amount] = headings;
        format!(
            "Sales summary\n\nTotal: {currency} {total}\nRows: {rows}\nSource SHA-256: {digest}\n\
             {location}Contract: {contract}\nOrder ID column: {order_id}\n\
             Currency column: {currency_column}\nSale amount column: {amount}\n"
        )
    }
}

fn reported_cents(total: &str) -> Option<i64> {
    let (_, fraction) = total.split_once('.')?;
    if fraction.len() != 2 || total == "-0.00" {
        return None;
    }
    decimal_cents(total)
}

pub(crate) fn decimal_cents(value: &str) -> Option<i64> {
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    let (whole, fraction) = match unsigned.split_once('.') {
        Some((_, "")) => return None,
        Some(parts) => parts,
        None => (unsigned, ""),
    };
    if !(1..=17).contains(&whole.len())
        || (whole.len() > 1 && whole.starts_with('0'))
        || fraction.len() > 2
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    // At most 19 digits fit easily in i128, including the magnitude of i64::MIN.
    let magnitude = whole
        .bytes()
        .chain(fraction.bytes())
        .chain(*b"00")
        .take(whole.len() + 2)
        .fold(0i128, |units, digit| units * 10 + i128::from(digit - b'0'));
    i64::try_from(if value.starts_with('-') {
        -magnitude
    } else {
        magnitude
    })
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn claimed_csv(source: &[u8], rows: usize, total: &str) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "source_sha256": ArtifactId::of(source).to_string(),
            "source_lines": (2..=rows + 1).collect::<Vec<_>>(),
            "csv_contract": "synthetic-sales-csv-v1", "rows": rows, "currency": "MXN", "total": total,
        }))
        .unwrap()
    }

    #[test]
    fn recomputes_signed_amounts_with_the_supported_row_endings_and_precisions() {
        for (source, rows, total) in [
            (
                b"order_id,currency,amount\n\"one_1\",\"MXN\",\"1\"\r\ntwo,MXN,-0.9\nthird,MXN,-0\n".as_slice(),
                3, "0.10",
            ),
            (
                b"order_id,currency,amount\rone,MXN,92233720368547758.07\rtwo,MXN,0.01\rthree,MXN,-92233720368547758.08",
                3, "0.00",
            ),
        ] {
            let verified = SalesSummary::for_snapshot(
                SalesFormat::Csv, source, &claimed_csv(source, rows, total),
            )
            .unwrap();
            assert_eq!(serde_json::to_value(verified).unwrap()["total"], total);
        }
    }

    #[test]
    fn refuses_wrong_totals_and_invalid_rows_even_with_a_matching_digest() {
        let header = b"order_id,currency,amount\n";
        let long_order = format!("{},MXN,1\n", "a".repeat(65));
        for (body, rows, claimed) in [
            (b"one,MXN,1\n".as_slice(), 1, "1.01"),
            (b"one,MXN,1\ntwo,MXN,0\n", 1, "1.00"),
            (b"one,MXN,1\n", 2, "1.00"),
            (b"\n", 1, "1.00"),
            (b"one,MXN\n", 1, "1.00"),
            (b"one,MXN,1,x\n", 1, "1.00"),
            (b"one,MXN,1\none,MXN,1\n", 2, "2.00"),
            (b"_one,MXN,1\n", 1, "1.00"),
            (b"o ne,MXN,1\n", 1, "1.00"),
            (b",MXN,1\n", 1, "1.00"),
            (long_order.as_bytes(), 1, "1.00"),
            (b"one,USD,1\n", 1, "1.00"),
            (b"one,MXN,\"1\n", 1, "1.00"),
            (b"one,MXN,1.\n", 1, "1.00"),
            (b"one,MXN,1.000\n", 1, "1.00"),
            (b"one,MXN,92233720368547758.08\n", 1, "0.00"),
            (b"one,MXN,-92233720368547758.09\n", 1, "0.00"),
            (b"one,MXN,92233720368547758.07\ntwo,MXN,0.01\n", 2, "0.00"),
        ] {
            let source = [header.as_slice(), body].concat();
            let report = claimed_csv(&source, rows, claimed);
            assert!(
                SalesSummary::parse(SalesFormat::Csv, ArtifactId::of(&source), &report).is_ok()
            );
            assert!(
                SalesSummary::for_snapshot(SalesFormat::Csv, &source, &report).is_err(),
                "{body:?}"
            );
        }
    }

    #[test]
    fn refuses_unbounded_live_snapshots_before_verifying_results() {
        for source in [vec![], vec![0; MAX_SNAPSHOT_BYTES + 1]] {
            assert_eq!(
                SalesSummary::for_snapshot(SalesFormat::Csv, &source, b"")
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidInput,
            );
        }
    }

    #[test]
    fn checks_mapped_csv_claims_against_the_selected_header() {
        let source = include_bytes!("../../../examples/sales-mapped.fixture.csv");
        let payload = |snapshot: &[u8], contract, columns: Option<serde_json::Value>| {
            let mut report = json!({
                "source_sha256": ArtifactId::of(snapshot).to_string(), "source_lines": [2, 3],
                "csv_contract": contract, "rows": 2, "currency": "MXN", "total": "0.09",
            });
            if let Some(columns) = columns {
                report["source_columns"] = columns;
            }
            serde_json::to_vec(&report).unwrap()
        };
        let mapping = json!({
            "order_id": "folio_pedido", "currency": "codigo_moneda", "amount": "importe_venta",
        });
        let mapped = "synthetic-sales-csv-v2";
        for snapshot in [
            source.as_slice(),
            b"\"importe_venta\",codigo_moneda,folio_pedido\r\n0.09,MXN,a\r\n0.00,MXN,b\r\n",
        ] {
            let body = payload(snapshot, mapped, Some(mapping.clone()));
            let summary = SalesSummary::for_snapshot(SalesFormat::Csv, snapshot, &body).unwrap();
            assert_eq!(
                summary.render_text(),
                format!(
                    "Sales summary\n\nTotal: MXN 0.09\nRows: 2\nSource SHA-256: {}\n\
                     CSV lines: 2-3\nContract: synthetic-sales-csv-v2\n\
                     Order ID column: folio_pedido\nCurrency column: codigo_moneda\n\
                     Sale amount column: importe_venta\n",
                    ArtifactId::of(snapshot)
                )
            );
            assert_eq!(
                serde_json::to_value(summary).unwrap()["source_columns"],
                mapping
            );
        }

        for (contract, columns) in [
            ("synthetic-sales-csv-v1", None),
            ("synthetic-sales-csv-v1", Some(mapping.clone())),
            (mapped, None),
            (
                mapped,
                Some(json!({
                    "order_id": "folio_pedido", "currency": "importe_venta", "amount": "codigo_moneda",
                })),
            ),
            (
                mapped,
                Some(json!({
                    "order_id": "folio_pedido", "currency": "codigo_moneda", "amount": "monto_venta",
                })),
            ),
        ] {
            let body = payload(source, contract, columns);
            assert!(SalesSummary::for_snapshot(SalesFormat::Csv, source, &body).is_err());
        }
        for snapshot in [
            b"importe_venta,folio_pedido,folio_pedido\n".as_slice(),
            b"importe_venta,codigo_moneda,folio_pedido,fecha\n",
            b"importe_venta,codigo_moneda,\"folio_pedido",
            b"\xef\xbb\xbfimporte_venta,codigo_moneda,folio_pedido\n",
            b"\xff,codigo_moneda,folio_pedido\n",
            &[b'a'; MAX_HEADER_BYTES + 1],
        ] {
            let body = payload(snapshot, mapped, Some(mapping.clone()));
            assert!(SalesSummary::for_snapshot(SalesFormat::Csv, snapshot, &body).is_err());
        }
    }

    #[test]
    fn renders_the_exact_total_and_worksheet_evidence_from_a_retained_summary() {
        let digest = ArtifactId::of(b"workbook fixture");
        let payload = serde_json::to_vec(&json!({
            "source_sha256": digest.to_string(), "worksheet": "Sales", "source_rows": [2],
            "xlsx_contract": "synthetic-sales-xlsx-v1", "rows": 1, "currency": "MXN",
            "total": "-92233720368547758.08",
        }))
        .unwrap();
        let summary = SalesSummary::parse(SalesFormat::Xlsx, digest, &payload).unwrap();
        let expected = format!(
            "Sales summary\n\nTotal: MXN -92233720368547758.08\nRows: 1\n\
             Source SHA-256: {digest}\nWorksheet: Sales\nWorksheet rows: 2\n\
             Contract: synthetic-sales-xlsx-v1\nOrder ID column: order_id\n\
             Currency column: currency\nSale amount column: amount\n"
        );
        assert_eq!(summary.render_text(), expected);
        let draft = summary.prepare_email_draft();
        assert_eq!(draft.body(), expected);
        assert_eq!(
            serde_json::to_value(draft).unwrap(),
            json!({ "state": "DRAFT", "subject": "Sales summary", "body": expected })
        );
    }

    #[test]
    fn total_requires_canonical_signed_minor_units() {
        for value in [
            "0.00",
            "0.09",
            "-0.01",
            "92233720368547758.07",
            "-92233720368547758.08",
        ] {
            assert!(reported_cents(value).is_some(), "{value}");
        }
        for value in [
            "-0.00",
            "+0.01",
            "01.00",
            "1",
            ".01",
            "1.x0",
            "1.000",
            "92233720368547758.08",
        ] {
            assert!(reported_cents(value).is_none(), "{value}");
        }
    }

    #[test]
    fn refuses_reports_over_the_protocol_limit() {
        let oversized = vec![b' '; MAX_SUMMARY_BYTES + 1];
        let error = SalesSummary::parse(SalesFormat::Csv, ArtifactId::of(b"fixture"), &oversized)
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("exceeds 64 KiB"));
    }
}
