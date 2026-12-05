//! Bounded, explicitly mapped statement reads and exact spending results.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::io;

use csv::Reader;
use serde::{Deserialize, Serialize};
use time::{Date, macros::format_description};

use crate::artifact::ArtifactId;
use crate::oouu::Review;
use crate::sales_summary::{MAX_SNAPSHOT_BYTES, decimal_cents};

const MAX_ROWS: usize = 1_000;
const MAX_COLUMNS: usize = 64;
const MAX_HEADING_BYTES: usize = 80;
const MAX_DESCRIPTION_BYTES: usize = 240;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DateOrder {
    #[default]
    Iso,
    MonthFirst,
    DayFirst,
}

impl DateOrder {
    fn read(self, raw: &str) -> Option<Date> {
        match self {
            Self::Iso => Date::parse(raw, format_description!("[year]-[month]-[day]")),
            Self::MonthFirst => Date::parse(
                raw,
                format_description!("[month padding:none]/[day padding:none]/[year]"),
            ),
            Self::DayFirst => Date::parse(
                raw,
                format_description!("[day padding:none]/[month padding:none]/[year]"),
            ),
        }
        .ok()
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChargeSign {
    #[default]
    Negative,
    Positive,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SpendingOptions {
    pub date: String,
    pub description: String,
    pub amount: String,
    pub currency: String,
    pub date_order: DateOrder,
    pub charge_sign: ChargeSign,
}

impl Default for SpendingOptions {
    fn default() -> Self {
        Self {
            date: "date".into(),
            description: "description".into(),
            amount: "amount".into(),
            currency: "MXN".into(),
            date_order: DateOrder::Iso,
            charge_sign: ChargeSign::Negative,
        }
    }
}

impl SpendingOptions {
    fn columns(&self) -> [&str; 3] {
        [&self.date, &self.description, &self.amount]
    }

    pub fn validate(&self) -> io::Result<()> {
        let columns = self.columns();
        if !columns.into_iter().all(valid_heading) || BTreeSet::from(columns).len() != 3 {
            return Err(invalid("Choose three different CSV headings for spending."));
        }
        if !matches!(
            self.currency.as_str(),
            "AUD" | "CAD" | "CHF" | "EUR" | "GBP" | "MXN" | "USD"
        ) {
            return Err(invalid("Choose a supported two-decimal currency."));
        }
        Ok(())
    }
}

#[derive(Debug)]
struct Transaction {
    line: u64,
    date: Date,
    description: String,
    spent: i128,
}

pub struct Statement {
    source: ArtifactId,
    currency: String,
    rows: Vec<Transaction>,
}

impl Statement {
    pub fn read(source: &[u8], options: &SpendingOptions) -> io::Result<Self> {
        options.validate()?;
        let mut reader = csv_reader(source)?;
        let headers = columns(&mut reader)?;
        let positions = options.columns().map(|heading| {
            headers
                .iter()
                .position(|candidate| candidate == heading)
                .ok_or_else(|| {
                    invalid(format!("Match the saved heading {heading:?} to this file."))
                })
        });
        let [date, description, amount] = positions;
        let (date, description, amount) = (date?, description?, amount?);
        let mut rows = Vec::new();
        for row in reader.records() {
            if rows.len() == MAX_ROWS {
                return Err(invalid("Choose a statement with up to 1,000 transactions."));
            }
            let row = row.map_err(|error| csv_error(&error))?;
            let line = row.position().map_or(0, csv::Position::line);
            let on_line = |text: &str| invalid(format!("CSV line {line}. {text}"));
            let date = options
                .date_order
                .read(row[date].trim())
                .ok_or_else(|| on_line("Use a valid date in the selected format."))?;
            let description = row[description]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if description.is_empty()
                || description.len() > MAX_DESCRIPTION_BYTES
                || description.chars().any(char::is_control)
            {
                return Err(on_line("Use a short description for the transaction."));
            }
            let amount = decimal_cents(row[amount].trim())
                .map(i128::from)
                .ok_or_else(|| on_line("Use a decimal point and up to two decimal digits."))?;
            rows.push(Transaction {
                line,
                date,
                description,
                spent: match options.charge_sign {
                    ChargeSign::Negative => -amount,
                    ChargeSign::Positive => amount,
                },
            });
        }
        if rows.is_empty() {
            return Err(invalid("Choose a CSV with at least one transaction."));
        }
        Ok(Self {
            source: ArtifactId::of(source),
            currency: options.currency.clone(),
            rows,
        })
    }

    pub(crate) fn review(&self) -> Review {
        let mut totals = BTreeMap::<_, (i128, i128)>::new();
        for row in &self.rows {
            let (out, incoming) = totals
                .entry((row.date.year(), row.date.month()))
                .or_default();
            *out += row.spent.max(0);
            *incoming += (-row.spent).max(0);
        }
        let mut report = format!("Spending review · {}\n\n", self.currency);
        let mut facts = BTreeMap::new();
        for ((year, month), (out, incoming)) in totals {
            let period = format!("{year:04}-{:02}", u8::from(month));
            let result = format!(
                "Money out {}  Money in {}  Net out {}",
                decimal(out),
                decimal(incoming),
                decimal(out - incoming)
            );
            let _ = writeln!(report, "{period}  {result}");
            facts.insert(format!("{period} {}", self.currency), result);
        }
        let _ = writeln!(
            report,
            "\n{} transactions\nSource SHA-256: {}\n\nSource rows",
            self.rows.len(),
            self.source
        );
        for row in &self.rows {
            let _ = writeln!(
                report,
                "Line {}  {}  {}  {}",
                row.line,
                row.date,
                decimal(row.spent),
                row.description
            );
        }
        Review {
            text: report,
            facts,
            dates: Vec::new(),
        }
    }
}

pub fn csv_headings(source: &[u8]) -> io::Result<Vec<String>> {
    columns(&mut csv_reader(source)?)
}

fn csv_reader(source: &[u8]) -> io::Result<Reader<&[u8]>> {
    if source.is_empty() || source.len() > MAX_SNAPSHOT_BYTES {
        return Err(invalid("Choose a CSV up to 1 MiB."));
    }
    Ok(Reader::from_reader(source))
}

fn columns(reader: &mut Reader<&[u8]>) -> io::Result<Vec<String>> {
    let headings: Vec<_> = reader
        .headers()
        .map_err(|error| csv_error(&error))?
        .iter()
        .map(|text| text.trim().to_owned())
        .collect();
    if !(3..=MAX_COLUMNS).contains(&headings.len())
        || !headings.iter().all(|name| valid_heading(name))
        || headings.iter().collect::<BTreeSet<_>>().len() != headings.len()
    {
        return Err(invalid("Use 3 to 64 distinct, short CSV headings."));
    }
    Ok(headings)
}

fn valid_heading(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_HEADING_BYTES
        && text.trim() == text
        && !text.chars().any(char::is_control)
}

fn csv_error(error: &csv::Error) -> io::Error {
    match error.position() {
        Some(position) => invalid(format!(
            "CSV line {}. Check the text and number of columns.",
            position.line()
        )),
        None => invalid("Check the CSV text and number of columns."),
    }
}

fn decimal(cents: i128) -> String {
    let magnitude = cents.unsigned_abs();
    let sign = if cents < 0 { "-" } else { "" };
    format!("{sign}{}.{:02}", magnitude / 100, magnitude % 100)
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_columns_keeps_signed_amounts_and_cites_rows() {
        let source =
            b"Memo,Value,Posted\n\"Shop, online\",25.85,12/3/2026\nRefund,-5.5,12/4/2026\n";
        let options = SpendingOptions {
            date: "Posted".into(),
            description: "Memo".into(),
            amount: "Value".into(),
            currency: "USD".into(),
            date_order: DateOrder::MonthFirst,
            charge_sign: ChargeSign::Positive,
        };
        assert_eq!(csv_headings(source).unwrap(), ["Memo", "Value", "Posted"]);
        let Review {
            text: report,
            facts,
            ..
        } = Statement::read(source, &options).unwrap().review();
        assert_eq!(
            facts["2026-12 USD"],
            "Money out 25.85  Money in 5.50  Net out 20.35"
        );
        assert!(report.contains("2026-12  Money out 25.85  Money in 5.50  Net out 20.35"));
        assert!(report.contains("Line 2  2026-12-03  25.85  Shop, online"));
        assert!(report.contains("Line 3  2026-12-04  -5.50  Refund"));
        assert!(report.contains(&ArtifactId::of(source).to_string()));
    }

    #[test]
    fn handles_wide_totals_and_day_first_dates_without_rounding() {
        let source =
            b"date,description,amount\n31/1/2026,first,-92233720368547758.08\n1/2/2026,credit,1\n";
        let options = SpendingOptions {
            date_order: DateOrder::DayFirst,
            ..Default::default()
        };
        let report = Statement::read(source, &options).unwrap().review().text;
        assert!(report.contains("2026-01  Money out 92233720368547758.08"));
        assert!(report.contains("2026-02  Money out 0.00  Money in 1.00  Net out -1.00"));
    }

    #[test]
    fn rejects_ambiguous_column_choices_and_bad_rows() {
        let options = SpendingOptions::default();
        let duplicate = SpendingOptions {
            amount: "date".into(),
            ..options.clone()
        };
        let currency = SpendingOptions {
            currency: "JPY".into(),
            ..options.clone()
        };
        assert!(duplicate.validate().is_err() && currency.validate().is_err());
        for source in [
            &b""[..],
            b"a,b,b\n",
            b"a,b,\n",
            b"a,b,c\n1,2,3\n",
            b"date,description,amount\n",
            b"date,description,amount\n2026-02-30,Fruit,-1.00\n",
            b"date,description,amount\n2026-02-01,,1.00\n",
            b"date,description,amount\n2026-02-01,Fruit,1.001\n",
            b"date,description,amount\n2026-02-01,Fruit\n",
            b"a,b,\xff\n",
        ] {
            assert!(Statement::read(source, &options).is_err(), "{source:?}");
        }
        let too_many = format!(
            "date,description,amount\n{}",
            "2026-01-02,Fruit,-1\n".repeat(1_001)
        );
        assert!(Statement::read(too_many.as_bytes(), &options).is_err());
        assert!(csv_headings(&vec![b'x'; MAX_SNAPSHOT_BYTES + 1]).is_err());
    }

    #[test]
    fn rejects_unsafe_headings_and_oversized_transaction_fields() {
        let options = SpendingOptions::default();
        for heading in [" date".into(), "long".repeat(30), "date\u{0000}".into()] {
            let settings = SpendingOptions {
                date: heading,
                ..options.clone()
            };
            assert!(settings.validate().is_err());
        }
        for description in ["long".repeat(70), "unsafe\u{0000}text".into()] {
            let data = format!("date,description,amount\n2026-02-01,{description},1\n");
            assert!(Statement::read(data.as_bytes(), &options).is_err());
        }
        assert!(csv_headings(b"one,two").is_err());
    }
}
