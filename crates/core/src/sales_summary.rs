//! Verify sales summaries before displaying or retaining them.

use std::io;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::artifact::ArtifactId;

pub const MAX_SUMMARY_BYTES: usize = 64 * 1024;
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

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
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
    pub(crate) fn matches(&self, format: SalesFormat, source: ArtifactId) -> bool {
        let (expected, digest) = match &self.0 {
            Report::Csv(report) => (SalesFormat::Csv, &report.source_sha256),
            Report::Xlsx(report) => (SalesFormat::Xlsx, &report.source_sha256),
        };
        format == expected && digest == &source.to_string()
    }

    /// Verify a live worker response against the immutable selected bytes.
    pub fn for_snapshot(format: SalesFormat, source: &[u8], payload: &[u8]) -> io::Result<Self> {
        let summary = Self::parse(format, ArtifactId::of(source), payload)?;
        summary.verify_source_columns(source)?;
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
            || !valid_total(total)
        {
            return Err(invalid(
                "sales worker summary violates the sales table contract",
            ));
        }
        Ok(Self(report))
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

    fn verify_source_columns(&self, source: &[u8]) -> io::Result<()> {
        let Report::Csv(summary) = &self.0 else {
            return Ok(());
        };
        let first_line = source[..source.len().min(MAX_HEADER_BYTES + 1)]
            .split(|byte| matches!(byte, b'\r' | b'\n'))
            .next()
            .unwrap_or_default();
        let mismatch = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "sales worker columns do not match the snapshot header",
            )
        };
        if first_line.len() > MAX_HEADER_BYTES {
            return Err(mismatch());
        }
        // Allowed names contain only normalized ASCII characters. Each heading
        // can be bare or quoted and occupies one comma-delimited field.
        let line = std::str::from_utf8(first_line).map_err(|_| mismatch())?;
        let header = line.split(',').map(|name| match name.as_bytes() {
            [b'"', .., b'"'] => &name[1..name.len() - 1],
            _ => name,
        });
        let matches = match &summary.source_columns {
            None => header.eq(CANONICAL_HEADER),
            Some(columns) => {
                header.clone().count() == 3
                    && columns
                        .fields()
                        .into_iter()
                        .all(|name| header.clone().filter(|field| *field == name).count() == 1)
            }
        };
        matches.then_some(()).ok_or_else(mismatch)
    }
}

fn valid_total(total: &str) -> bool {
    let (sign, unsigned) = match total.strip_prefix('-') {
        Some(value) => ("-", value),
        None => ("", total),
    };
    let Some((whole, cents)) = unsigned.split_once('.') else {
        return false;
    };
    if !(1..=17).contains(&whole.len())
        || (whole.len() > 1 && whole.starts_with('0'))
        || cents.len() != 2
        || !whole
            .bytes()
            .chain(cents.bytes())
            .all(|byte| byte.is_ascii_digit())
        || total == "-0.00"
    {
        return false;
    }
    format!("{sign}{whole}{cents}").parse::<i64>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        assert_eq!(
            summary.render_text(),
            format!(
                "Sales summary\n\nTotal: MXN -92233720368547758.08\nRows: 1\n\
                 Source SHA-256: {digest}\nWorksheet: Sales\nWorksheet rows: 2\n\
                 Contract: synthetic-sales-xlsx-v1\nOrder ID column: order_id\n\
                 Currency column: currency\nSale amount column: amount\n"
            )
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
            assert!(valid_total(value), "{value}");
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
            assert!(!valid_total(value), "{value}");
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
