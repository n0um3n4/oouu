//! Independently check the fixed sales CSV contract against selected bytes.

use std::collections::HashSet;
use std::io;

use super::{
    CANONICAL_HEADER, CsvSummary, MAX_DATA_ROWS, MAX_HEADER_BYTES, MAX_SNAPSHOT_BYTES, Report,
    SALES_HEADER_ALIASES, SalesSummary, SourceColumns, decimal_cents, reported_cents,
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

    fn amounts(mut self) -> io::Result<Vec<i64>> {
        let mut orders = HashSet::new();
        let mut amounts = Vec::new();
        while let Some(line) = next_line(&mut self.rows) {
            if amounts.len() == MAX_DATA_ROWS {
                return Err(invalid("sales CSV exceeds 1,000 rows"));
            }
            let record = fields(line).ok_or_else(|| invalid("sales CSV rows need three fields"))?;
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
            amounts.push(amount);
        }
        if amounts.is_empty() {
            return Err(invalid("sales CSV needs at least one sale"));
        }
        Ok(amounts)
    }
}

pub(super) fn verify(source: &[u8], summary: &CsvSummary) -> io::Result<()> {
    let snapshot = CsvSnapshot::open(source, summary.source_columns.as_ref())?;
    let amounts = snapshot.amounts()?;
    if amounts.len() != summary.rows || Some(total(&amounts)?) != reported_cents(&summary.total) {
        return Err(invalid(
            "sales worker total or row count does not match the CSV snapshot",
        ));
    }
    Ok(())
}

/// Bounded, independently validated rows and their original file identity.
#[derive(Clone, Debug)]
pub struct SalesRows {
    digest: crate::artifact::ArtifactId,
    columns: Option<SourceColumns<String>>,
    amounts: Vec<(usize, i64)>,
}

impl SalesRows {
    pub fn read(source: &[u8]) -> io::Result<Self> {
        if source.is_empty() || source.len() > MAX_SNAPSHOT_BYTES {
            return Err(invalid("a sales CSV must fit in 1 MiB"));
        }
        let mut text = std::str::from_utf8(source).map_err(|_| invalid("use a UTF-8 sales CSV"))?;
        let header = next_line(&mut text)
            .filter(|line| line.len() <= MAX_HEADER_BYTES)
            .and_then(fields)
            .ok_or_else(|| invalid("use three sales column headings"))?;
        let columns = if header == CANONICAL_HEADER {
            None
        } else {
            let [order_id, currency, amount] = SALES_HEADER_ALIASES.fields().map(|aliases| {
                let mut matches = header
                    .iter()
                    .filter(|heading| aliases.iter().any(|alias| alias == **heading));
                let heading = matches.next()?;
                matches.next().is_none().then(|| (*heading).to_owned())
            });
            let missing = || invalid("use recognized headings for order ID, currency, and amount");
            Some(SourceColumns {
                order_id: order_id.ok_or_else(missing)?,
                currency: currency.ok_or_else(missing)?,
                amount: amount.ok_or_else(missing)?,
            })
        };
        let amounts = CsvSnapshot::open(source, columns.as_ref())?.amounts()?;
        Ok(Self {
            digest: crate::artifact::ArtifactId::of(source),
            columns,
            amounts: (2..).zip(amounts).collect(),
        })
    }

    pub(super) fn summarize(self) -> io::Result<SalesSummary> {
        let cents = total(self.amounts.iter().map(|(_, amount)| amount))?;
        Ok(SalesSummary(Report::Csv(CsvSummary {
            source_sha256: self.digest.to_string(),
            source_lines: self.amounts.iter().map(|(line, _)| *line).collect(),
            csv_contract: if self.columns.is_some() {
                "synthetic-sales-csv-v2"
            } else {
                "synthetic-sales-csv-v1"
            }
            .into(),
            source_columns: self.columns,
            rows: self.amounts.len(),
            currency: "MXN".into(),
            total: money(cents),
        })))
    }

    pub fn positive(&self) -> Self {
        Self {
            amounts: self
                .amounts
                .iter()
                .copied()
                .filter(|(_, cents)| *cents > 0)
                .collect(),
            digest: self.digest,
            columns: self.columns.clone(),
        }
    }

    pub fn group_currency(&self) -> io::Result<String> {
        let cents = total(self.amounts.iter().map(|(_, amount)| amount))?;
        let lines = self
            .amounts
            .iter()
            .map(|(line, _)| line.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        Ok(format!(
            "Sales grouped by currency\n\nMXN {}\nSales included: {}\nCSV lines: {}\nSource file check: {}\n",
            money(cents),
            self.amounts.len(),
            if lines.is_empty() { "None" } else { &lines },
            self.digest
        ))
    }
}

fn total<'a>(amounts: impl IntoIterator<Item = &'a i64>) -> io::Result<i64> {
    let cents: i128 = amounts.into_iter().map(|amount| i128::from(*amount)).sum();
    i64::try_from(cents).map_err(|_| invalid("the total exceeds the supported range"))
}

fn money(cents: i64) -> String {
    let magnitude = cents.unsigned_abs();
    let sign = if cents < 0 { "-" } else { "" };
    format!("{sign}{}.{:02}", magnitude / 100, magnitude % 100)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_exact_totals_and_evidence_from_canonical_and_mapped_sales() {
        let previous = include_bytes!("../../../../examples/sales-previous.fixture.csv");
        let mapped = include_bytes!("../../../../examples/sales-mapped.fixture.csv");
        for (fixture, amount) in [(&previous[..], "3.50"), (&mapped[..], "0.09")] {
            let summary = SalesSummary::summarize_csv(fixture).unwrap();
            assert!(
                summary
                    .render_text()
                    .contains(&format!("Total: MXN {amount}"))
            );
            assert!(summary.render_text().contains("CSV lines: 2-3"));
        }
        let positive = SalesRows::read(mapped)
            .unwrap()
            .positive()
            .group_currency()
            .unwrap();
        assert!(positive.contains("MXN 0.10\nSales included: 1\nCSV lines: 2"));
    }

    #[test]
    fn rejects_unverifiable_sales_before_producing_results() {
        for fixture in [
            &b""[..],
            b"\xff",
            b"sale,id,coin\n1,MXN,1.00\n",
            b"order_id,currency,amount\n",
            b"order_id,currency,amount\n1,MXN\n",
            b"order_id,currency,amount\n1,USD,1.25\n",
            b"order_id,currency,amount\n1,MXN,0.1\n1,MXN,0.2\n",
            b"order_id,currency,amount\n1,MXN,1.002\n",
            b"order_id,currency,amount\n1,MXN,92233720368547758.07\n2,MXN,0.01\n",
        ] {
            assert!(SalesSummary::summarize_csv(fixture).is_err(), "{fixture:?}");
        }
        let mut fixture = String::from("order_id,currency,amount\n");
        for row in 1..=1_001 {
            fixture.push_str(&format!("{row},MXN,1.25\n"));
        }
        assert!(SalesRows::read(fixture.as_bytes()).is_err());
    }
}
