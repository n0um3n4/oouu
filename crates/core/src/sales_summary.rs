//! Verify sales summaries before displaying or retaining them.

use std::io;

use serde::{Deserialize, Serialize};

use crate::artifact::ArtifactId;

pub const MAX_SUMMARY_BYTES: usize = 64 * 1024;
const MAX_DATA_ROWS: usize = 1_000;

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
    rows: usize,
    currency: String,
    total: String,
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

impl SalesSummary {
    pub(crate) fn matches(&self, format: SalesFormat, source: ArtifactId) -> bool {
        let (expected, digest) = match &self.0 {
            Report::Csv(report) => (SalesFormat::Csv, &report.source_sha256),
            Report::Xlsx(report) => (SalesFormat::Xlsx, &report.source_sha256),
        };
        format == expected && digest == &source.to_string()
    }

    pub fn parse(format: SalesFormat, source: ArtifactId, payload: &[u8]) -> io::Result<Self> {
        let invalid = |message| io::Error::new(io::ErrorKind::InvalidData, message);
        if payload.len() > MAX_SUMMARY_BYTES {
            return Err(invalid("sales worker summary exceeds 64 KiB"));
        }
        let report = match format {
            SalesFormat::Csv => {
                let report: CsvSummary = serde_json::from_slice(payload)
                    .map_err(|_| invalid("invalid CSV worker summary fields"))?;
                if report.csv_contract != "synthetic-sales-csv-v1" {
                    return Err(invalid("unsupported CSV summary contract"));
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
        let (digest, rows, coordinates, currency, total) = match &report {
            Report::Csv(row) => (
                &row.source_sha256,
                row.rows,
                &row.source_lines,
                &row.currency,
                &row.total,
            ),
            Report::Xlsx(row) => (
                &row.source_sha256,
                row.rows,
                &row.source_rows,
                &row.currency,
                &row.total,
            ),
        };
        if digest != &source.to_string() {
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
