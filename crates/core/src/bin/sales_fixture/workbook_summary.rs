//! Validate a worker summary of an explicitly selected spreadsheet snapshot.

use std::io::{self, Read};
use std::time::{Duration, Instant};

use oouu_core::artifact::ArtifactId;
use serde::Deserialize;

use super::worker::{Transport, WorkerBudget};

const MAX_SNAPSHOT_BYTES: usize = 1024 * 1024;
const MAX_DATA_ROWS: usize = 1_000;
const CSV_REQUEST: &[u8] = b"{\"schema_version\":1,\"operation\":\"sales.summarize\"}\n";
const CSV_RESPONSE: &[u8] = b"{\"schema_version\":1,\"result\":\"sales.summarize\"}\n";
const XLSX_REQUEST: &[u8] = b"{\"schema_version\":1,\"operation\":\"sales.summarize_xlsx\"}\n";
const XLSX_RESPONSE: &[u8] = b"{\"schema_version\":1,\"result\":\"sales.summarize_xlsx\"}\n";

#[derive(Clone, Copy)]
pub(super) enum Format {
    Csv,
    Xlsx,
}

impl Format {
    fn frames(self) -> (&'static [u8], &'static [u8]) {
        match self {
            Self::Csv => (CSV_REQUEST, CSV_RESPONSE),
            Self::Xlsx => (XLSX_REQUEST, XLSX_RESPONSE),
        }
    }
}

pub(super) fn summarize(
    format: Format,
    input: impl Read,
    worker: &Transport,
) -> io::Result<Vec<u8>> {
    let (header, _) = format.frames();
    let mut request = header.to_vec();
    input
        .take(MAX_SNAPSHOT_BYTES as u64 + 1)
        .read_to_end(&mut request)?;
    let source = &request[header.len()..];
    if source.is_empty() || source.len() > MAX_SNAPSHOT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "sales input requires a snapshot of up to 1 MiB",
        ));
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    let response = worker.exchange(&request, WorkerBudget::new(deadline, &|| Ok(())))?;
    Ok(checked_payload(format, source, &response)?.to_vec())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CsvSummary {
    source_sha256: String,
    source_lines: Vec<usize>,
    csv_contract: String,
    rows: usize,
    currency: String,
    total: String,
}

#[derive(Deserialize)]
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

fn checked_payload<'a>(format: Format, source: &[u8], response: &'a [u8]) -> io::Result<&'a [u8]> {
    let invalid = |message| io::Error::new(io::ErrorKind::InvalidData, message);
    let payload = response
        .strip_prefix(format.frames().1)
        .ok_or_else(|| invalid("invalid sales summary response header"))?;
    let (digest, rows, coordinates, currency, total) = match format {
        Format::Csv => {
            let summary: CsvSummary = serde_json::from_slice(payload)
                .map_err(|_| invalid("invalid CSV worker summary fields"))?;
            if summary.csv_contract != "synthetic-sales-csv-v1" {
                return Err(invalid("unsupported CSV summary contract"));
            }
            (
                summary.source_sha256,
                summary.rows,
                summary.source_lines,
                summary.currency,
                summary.total,
            )
        }
        Format::Xlsx => {
            let summary: XlsxSummary = serde_json::from_slice(payload)
                .map_err(|_| invalid("invalid XLSX worker summary fields"))?;
            if summary.xlsx_contract != "synthetic-sales-xlsx-v1" || summary.worksheet != "Sales" {
                return Err(invalid("unsupported XLSX summary contract or worksheet"));
            }
            (
                summary.source_sha256,
                summary.rows,
                summary.source_rows,
                summary.currency,
                summary.total,
            )
        }
    };
    if digest != ArtifactId::of(source).to_string() {
        return Err(invalid(
            "sales worker summary has the wrong snapshot digest",
        ));
    }
    if currency != "MXN"
        || !(1..=MAX_DATA_ROWS).contains(&rows)
        || !coordinates.into_iter().eq(2..=rows + 1)
        || !valid_total(&total)
    {
        return Err(invalid(
            "sales worker summary violates the sales table contract",
        ));
    }
    Ok(payload)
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
    fn refuses_a_wrong_frame_or_summary_scope() {
        let source = b"workbook";
        let summary = json!({
            "source_sha256": ArtifactId::of(source).to_string(),
            "worksheet": "Sales", "source_rows": [2, 3],
            "xlsx_contract": "synthetic-sales-xlsx-v1", "rows": 2, "currency": "MXN",
            "total": "0.09",
        });
        let body = serde_json::to_vec(&summary).unwrap();
        assert!(checked_payload(Format::Xlsx, source, &body).is_err());
        assert_eq!(
            checked_payload(Format::Xlsx, source, &[XLSX_RESPONSE, &body].concat()).unwrap(),
            body
        );
        for (field, value) in [
            ("source_sha256", json!("bad")),
            ("worksheet", json!("Other")),
            ("source_rows", json!([2, 4])),
            ("rows", json!(0)),
            ("rows", json!(1_001)),
            ("xlsx_contract", json!("unknown")),
            ("currency", json!("USD")),
            ("total", json!("0.091")),
            ("draft", json!({})),
        ] {
            let mut changed = summary.clone();
            changed[field] = value;
            let response = [XLSX_RESPONSE, &serde_json::to_vec(&changed).unwrap()].concat();
            assert!(
                checked_payload(Format::Xlsx, source, &response).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn verifies_csv_framing_contract_and_provenance_before_returning_a_summary() {
        let source = b"order_id,currency,amount\r\nrefund,MXN,-0.01\r\n";
        let summary = json!({
            "source_sha256": ArtifactId::of(source).to_string(),
            "source_lines": [2], "csv_contract": "synthetic-sales-csv-v1",
            "rows": 1, "currency": "MXN", "total": "-0.01",
        });
        let payload = serde_json::to_vec(&summary).unwrap();
        let response = [CSV_RESPONSE, &payload].concat();
        assert_eq!(
            checked_payload(Format::Csv, source, &response).unwrap(),
            payload
        );
        assert!(checked_payload(Format::Xlsx, source, &response).is_err());
        assert!(checked_payload(Format::Csv, b"replacement", &response).is_err());
        for (field, value) in [
            ("csv_contract", json!("unknown")),
            ("source_lines", json!([1])),
            ("total", json!("-0.001")),
            ("draft", json!({})),
        ] {
            let mut changed = summary.clone();
            changed[field] = value;
            let response = [CSV_RESPONSE, &serde_json::to_vec(&changed).unwrap()].concat();
            assert!(
                checked_payload(Format::Csv, source, &response).is_err(),
                "{field}"
            );
        }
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
    fn rejects_empty_and_oversized_snapshots_before_opening_a_worker() {
        let worker = Transport::Python("/absent".into());
        for source in [vec![], vec![0; MAX_SNAPSHOT_BYTES + 1]] {
            assert_eq!(
                summarize(Format::Csv, source.as_slice(), &worker)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidInput
            );
        }
    }
}
