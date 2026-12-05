//! Independently check the fixed sales CSV contract against selected bytes.

use std::collections::HashSet;
use std::io;

use super::{
    CANONICAL_HEADER, CsvSummary, MAX_HEADER_BYTES, SourceColumns, decimal_cents, reported_cents,
};

struct CsvSnapshot<'a> {
    rows: &'a str,
    columns: SourceColumns<usize>,
}

impl<'a> CsvSnapshot<'a> {
    fn open(source: &'a [u8], claimed: Option<&SourceColumns<String>>) -> io::Result<Self> {
        let mut rows = str::from_utf8(source).map_err(|_| invalid("sales CSV must use UTF-8"))?;
        let mismatch = || invalid("sales worker columns do not match the snapshot header");
        let header = next_line(&mut rows)
            .filter(|line| line.len() <= MAX_HEADER_BYTES)
            .and_then(fields)
            .ok_or_else(mismatch)?;
        let names = match claimed {
            Some(columns) => columns.fields().map(String::as_str),
            None if header == CANONICAL_HEADER => CANONICAL_HEADER,
            None => return Err(mismatch()),
        };
        let [Some(order_id), Some(currency), Some(amount)] =
            names.map(|name| header.iter().position(|heading| *heading == name))
        else {
            return Err(mismatch());
        };
        Ok(Self {
            rows,
            columns: SourceColumns {
                order_id,
                currency,
                amount,
            },
        })
    }

    fn total(mut self, expected_rows: usize) -> io::Result<i128> {
        let mut orders = HashSet::with_capacity(expected_rows);
        let mut total = 0i128;
        for _ in 0..expected_rows {
            let record = next_line(&mut self.rows)
                .and_then(fields)
                .ok_or_else(|| invalid("sales CSV rows do not match the summary"))?;
            let order = record[self.columns.order_id];
            if !valid_order_id(order)
                || !orders.insert(order)
                || record[self.columns.currency] != "MXN"
            {
                return Err(invalid(
                    "sales CSV requires distinct order IDs and MXN currency",
                ));
            }
            let amount = decimal_cents(record[self.columns.amount]).ok_or_else(|| {
                invalid("sales CSV requires exact amounts in signed 64-bit cents")
            })?;
            // The summary admits at most 1,000 rows of signed 64-bit cents.
            total += i128::from(amount);
        }
        if !self.rows.is_empty() {
            return Err(invalid("sales CSV rows do not match the summary"));
        }
        Ok(total)
    }
}

pub(super) fn verify(source: &[u8], summary: &CsvSummary) -> io::Result<()> {
    let snapshot = CsvSnapshot::open(source, summary.source_columns.as_ref())?;
    let total = snapshot.total(summary.rows)?;
    if reported_cents(&summary.total).map(i128::from) != Some(total) {
        return Err(invalid(
            "sales worker total does not match the CSV snapshot",
        ));
    }
    Ok(())
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn next_line<'a>(input: &mut &'a str) -> Option<&'a str> {
    if input.is_empty() {
        return None;
    }
    let Some(end) = input.find(['\r', '\n']) else {
        return Some(std::mem::take(input));
    };
    let (line, rest) = input.split_at(end);
    *input = rest.strip_prefix("\r\n").unwrap_or(&rest[1..]);
    Some(line)
}

fn fields(line: &str) -> Option<[&str; 3]> {
    let (first, rest) = line.split_once(',')?;
    let (second, third) = rest.split_once(',')?;
    if third.contains(',') {
        return None;
    }
    // The typed sales fields admit bare or quoted values with no embedded
    // quotes, commas or line breaks. Their validators reject those characters.
    Some([first, second, third].map(|field| match field.as_bytes() {
        [b'"', .., b'"'] => &field[1..field.len() - 1],
        _ => field,
    }))
}

fn valid_order_id(order: &str) -> bool {
    let [first, rest @ ..] = order.as_bytes() else {
        return false;
    };
    order.len() <= 64
        && first.is_ascii_alphanumeric()
        && rest
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}
