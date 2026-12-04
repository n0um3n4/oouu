//! Validate the isolated worker's value-only workbook response.

use std::io::{self, Read};
use std::time::{Duration, Instant};

use oouu_core::artifact::ArtifactId;
use serde::Deserialize;

use super::worker::{Transport, WorkerBudget};

const MAX_SNAPSHOT_BYTES: usize = 1024 * 1024;
const MAX_DATA_ROWS: usize = 1_000;
const REQUEST: &[u8] = b"{\"schema_version\":1,\"operation\":\"sales.summarize_xlsx\"}\n";
const RESPONSE: &[u8] = b"{\"schema_version\":1,\"result\":\"sales.summarize_xlsx\"}\n";

pub(super) fn summarize(input: impl Read, worker: &Transport) -> io::Result<Vec<u8>> {
    let mut request = REQUEST.to_vec();
    input
        .take(MAX_SNAPSHOT_BYTES as u64 + 1)
        .read_to_end(&mut request)?;
    let source = &request[REQUEST.len()..];
    if source.is_empty() || source.len() > MAX_SNAPSHOT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "sales XLSX input requires a snapshot of up to 1 MiB",
        ));
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    let response = worker.exchange(&request, WorkerBudget::new(deadline, &|| Ok(())))?;
    Ok(checked_payload(source, &response)?.to_vec())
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

fn checked_payload<'a>(source: &[u8], response: &'a [u8]) -> io::Result<&'a [u8]> {
    let invalid = |message| io::Error::new(io::ErrorKind::InvalidData, message);
    let payload = response
        .strip_prefix(RESPONSE)
        .ok_or_else(|| invalid("invalid XLSX worker response header"))?;
    let summary: XlsxSummary = serde_json::from_slice(payload)
        .map_err(|_| invalid("invalid XLSX worker summary fields"))?;
    if summary.source_sha256 != ArtifactId::of(source).to_string() {
        return Err(invalid("XLSX worker summary has the wrong snapshot digest"));
    }
    if summary.xlsx_contract != "synthetic-sales-xlsx-v1"
        || summary.worksheet != "Sales"
        || summary.currency != "MXN"
        || !(1..=MAX_DATA_ROWS).contains(&summary.rows)
        || !summary.source_rows.iter().copied().eq(2..=summary.rows + 1)
        || !valid_total(&summary.total)
    {
        return Err(invalid(
            "XLSX worker summary violates the sales table contract",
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
        assert!(checked_payload(source, &body).is_err());
        assert_eq!(
            checked_payload(source, &[RESPONSE, &body].concat()).unwrap(),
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
            let response = [RESPONSE, &serde_json::to_vec(&changed).unwrap()].concat();
            assert!(checked_payload(source, &response).is_err(), "{field}");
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
                summarize(source.as_slice(), &worker).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
    }
}
