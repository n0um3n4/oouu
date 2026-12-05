//! Validate a worker summary of an explicitly selected spreadsheet snapshot.

use std::io::{self, Read};
use std::time::{Duration, Instant};

pub(super) use oouu_core::sales_summary::SalesFormat as Format;
use oouu_core::sales_summary::{MAX_SNAPSHOT_BYTES, SalesSummary};

use super::worker::{Transport, WorkerBudget};

const CSV_REQUEST: &[u8] = b"{\"schema_version\":1,\"operation\":\"sales.summarize\"}\n";
const CSV_RESPONSE: &[u8] = b"{\"schema_version\":1,\"result\":\"sales.summarize\"}\n";
const XLSX_REQUEST: &[u8] = b"{\"schema_version\":1,\"operation\":\"sales.summarize_xlsx\"}\n";
const XLSX_RESPONSE: &[u8] = b"{\"schema_version\":1,\"result\":\"sales.summarize_xlsx\"}\n";

fn frames(format: Format) -> (&'static [u8], &'static [u8]) {
    match format {
        Format::Csv => (CSV_REQUEST, CSV_RESPONSE),
        Format::Xlsx => (XLSX_REQUEST, XLSX_RESPONSE),
    }
}

pub(super) fn summarize(
    format: Format,
    input: impl Read,
    worker: &Transport,
) -> io::Result<Vec<u8>> {
    let (header, _) = frames(format);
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

fn checked_payload<'a>(format: Format, source: &[u8], response: &'a [u8]) -> io::Result<&'a [u8]> {
    let payload = response.strip_prefix(frames(format).1).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid sales summary response header",
        )
    })?;
    SalesSummary::for_snapshot(format, source, payload)?;
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oouu_core::artifact::ArtifactId;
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
            ("total", json!("-0.02")),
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
