use std::collections::BTreeMap;
use std::fmt::Write;
use std::io;

use chrono::{Days, NaiveDate};
use serde::{Deserialize, de::DeserializeOwned};

use crate::artifact::ArtifactId;
use crate::sales_summary::{MAX_SNAPSHOT_BYTES, decimal_cents};

use crate::oouu::{DueDate, Review};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bill {
    service: String,
    billed: String,
    amount: String,
    currency: String,
    renews: String,
}

pub(crate) fn bills(source: &[u8]) -> io::Result<Review> {
    let mut report = String::from("Bills and renewals\n\n");
    let mut facts = BTreeMap::new();
    let mut upcoming = Vec::new();
    for (line, bill) in csv_rows::<Bill>(source)? {
        let service = short_text(&bill.service, line)?;
        let billed = date(&bill.billed, line)?;
        let renews = date(&bill.renews, line)?;
        let charge = amount(&bill.amount, &bill.currency, line)?;
        if renews < billed {
            return Err(at(line, "The renewal date comes before the bill date."));
        }
        let detail = format!("{} {} · renews {renews}", bill.currency, money(charge));
        unique(&mut facts, service, &detail, line)?;
        upcoming.push(DueDate {
            label: format!("{service} renewal"),
            on: renews.to_string(),
        });
        let _ = writeln!(
            report,
            "{service} · {detail} (line {line}, billed {billed})"
        );
    }
    Ok(source_review(report, facts, upcoming, source))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Service {
    item: String,
    serviced: String,
    repeat_days: u16,
    reference: String,
}

pub(crate) fn maintenance(source: &[u8]) -> io::Result<Review> {
    let mut report = String::from("Home maintenance\n\n");
    let mut facts = BTreeMap::new();
    let mut upcoming = Vec::new();
    let mut dates = Vec::new();
    for (line, service) in csv_rows::<Service>(source)? {
        let item = short_text(&service.item, line)?;
        let reference = short_text(&service.reference, line)?;
        if !(1..=3_650).contains(&service.repeat_days) {
            return Err(at(line, "Choose an interval of 1 to 3,650 days."));
        }
        let serviced = date(&service.serviced, line)?;
        let next = serviced
            .checked_add_days(Days::new(u64::from(service.repeat_days)))
            .ok_or_else(|| at(line, "Choose an earlier service date or shorter interval."))?;
        let detail = format!("Next service {next} · {reference}");
        unique(&mut facts, item, &detail, line)?;
        upcoming.push(DueDate {
            label: format!("{item} service"),
            on: next.to_string(),
        });
        dates.push((
            next,
            format!("{item} · {detail} (line {line}, last serviced {serviced})"),
        ));
    }
    dates.sort_unstable();
    for (_, item) in dates {
        let _ = writeln!(report, "{item}");
    }
    Ok(source_review(report, facts, upcoming, source))
}

pub(crate) fn csv_rows<T: DeserializeOwned>(source: &[u8]) -> io::Result<Vec<(u64, T)>> {
    if source.is_empty() || source.len() > MAX_SNAPSHOT_BYTES {
        return Err(at(1, "Choose a CSV file up to 1 MiB."));
    }
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(source);
    let headings = reader
        .headers()
        .map_err(|_| at(1, "Check the CSV headings."))?
        .clone();
    let mut result = Vec::new();
    for row in reader.records() {
        let row = row.map_err(|error| {
            at(
                error.position().map_or(1, csv::Position::line),
                "Check the CSV row.",
            )
        })?;
        let line = row.position().map_or(1, csv::Position::line);
        if result.len() == 1_000 {
            return Err(at(line, "Choose up to 1,000 rows."));
        }
        let value = row
            .deserialize(Some(&headings))
            .map_err(|_| at(line, "Check the values and headings against the template."))?;
        result.push((line, value));
    }
    if result.is_empty() {
        return Err(at(1, "Add at least one row."));
    }
    Ok(result)
}

pub(crate) fn short_text(text: &str, line: u64) -> io::Result<&str> {
    if text.is_empty() || text.len() > 240 || text.chars().any(char::is_control) {
        return Err(at(line, "Use a short, readable name."));
    }
    Ok(text)
}

pub(crate) fn date(value: &str, line: u64) -> io::Result<NaiveDate> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| at(line, "Use a date as YYYY-MM-DD."))
}

pub(crate) fn amount(value: &str, currency: &str, line: u64) -> io::Result<i128> {
    if !matches!(
        currency,
        "AUD" | "CAD" | "CHF" | "EUR" | "GBP" | "MXN" | "USD"
    ) {
        return Err(at(line, "Choose a supported two-decimal currency."));
    }
    decimal_cents(value)
        .filter(|cents| *cents >= 0)
        .map(i128::from)
        .ok_or_else(|| {
            at(
                line,
                "Use a non-negative amount with up to two decimal digits.",
            )
        })
}

pub(crate) fn money(cents: i128) -> String {
    let magnitude = cents.unsigned_abs();
    let sign = if cents < 0 { "-" } else { "" };
    format!("{sign}{}.{:02}", magnitude / 100, magnitude % 100)
}

pub(crate) fn unique(
    facts: &mut BTreeMap<String, String>,
    name: &str,
    value: &str,
    line: u64,
) -> io::Result<()> {
    if facts.insert(name.to_owned(), value.to_owned()).is_some() {
        return Err(at(line, "Each item needs a unique name."));
    }
    Ok(())
}

fn source_review(
    mut report: String,
    facts: BTreeMap<String, String>,
    dates: Vec<DueDate>,
    source: &[u8],
) -> Review {
    let _ = writeln!(report, "\nSource SHA-256: {}", ArtifactId::of(source));
    Review {
        text: report,
        facts,
        dates,
    }
}

pub(crate) fn at(line: u64, text: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("CSV line {line}. {text}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepares_bill_and_service_dates_and_keeps_source_lines() {
        let bill = include_bytes!("../../../examples/bills.fixture.csv");
        let Review {
            text: report,
            facts,
            dates,
        } = bills(bill).unwrap();
        assert_eq!(dates[0].label, "Internet renewal");
        assert!(report.contains("Internet · MXN 499.50 · renews 2026-12-18 (line 2"));
        assert_eq!(facts["Internet"], "MXN 499.50 · renews 2026-12-18");
        let service = include_bytes!("../../../examples/home-maintenance.fixture.csv");
        let Review {
            text: report,
            facts,
            dates,
        } = maintenance(service).unwrap();
        assert_eq!(dates[0].on, "2026-12-12");
        assert!(report.contains("Next service 2026-12-12 · Water filter manual"));
        assert!(facts["Water filter"].contains("2026-12-12"));
    }

    #[test]
    fn flags_incomplete_dates_amounts_and_duplicate_items() {
        let header = "service,billed,amount,currency,renews";
        for row in [
            "",
            "Cable,2026-12-04,-4,MXN,2026-12-28",
            "Cable,2026-12-04,4,JPY,2026-12-28",
            "Cable,2026-12-04,4,MXN,2026-11-28",
            "Cable,11/3,4,MXN,2026-12-28",
            ",2026-12-04,4,MXN,2026-12-28",
            "Cable,2026-12-04,4,MXN,2026-12-28\nCable,2026-12-04,4,MXN,2026-12-28",
        ] {
            assert!(bills(format!("{header}\n{row}").as_bytes()).is_err());
        }
        assert!(
            maintenance(b"item,serviced,repeat_days,reference\nFilter,2026-12-01,0,Manual\n")
                .is_err()
        );
        assert!(maintenance(b"item,wrong,header,format\nA,B,C,D\n").is_err());
        assert!(bills(b"").is_err());
    }
}
