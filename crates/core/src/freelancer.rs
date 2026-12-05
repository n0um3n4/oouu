use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::io;

use serde::Deserialize;

use crate::artifact::ArtifactId;
use crate::household::{amount, at, csv_rows, date, money, short_text, unique};
use crate::oouu::{DueDate, Review};
use crate::sales_summary::decimal_cents;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hours {
    invoice_id: String,
    hours: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Invoice {
    invoice_id: String,
    client: String,
    hours: String,
    amount: String,
    currency: String,
    due: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Payment {
    payment_id: String,
    invoice_id: String,
    amount: String,
    currency: String,
}

pub(crate) fn reconcile(timesheet: &[u8], invoices: &[u8], payments: &[u8]) -> io::Result<Review> {
    let mut worked = BTreeMap::<String, i128>::new();
    for (line, entry) in csv_rows::<Hours>(timesheet)? {
        short_text(&entry.invoice_id, line)?;
        *worked.entry(entry.invoice_id).or_default() += hours(&entry.hours, line)?;
    }
    let mut paid = BTreeMap::<(String, String), i128>::new();
    let mut payment_ids = BTreeSet::new();
    for (line, payment) in csv_rows::<Payment>(payments)? {
        short_text(&payment.invoice_id, line)?;
        if !payment_ids.insert(short_text(&payment.payment_id, line)?.to_owned()) {
            return Err(at(line, "List each payment ID once."));
        }
        let value = amount(&payment.amount, &payment.currency, line)?;
        *paid
            .entry((payment.invoice_id, payment.currency))
            .or_default() += value;
    }
    let mut report = String::from("Freelancer Friday\n");
    let mut facts = BTreeMap::new();
    let mut dates = Vec::new();
    for (line, invoice) in csv_rows::<Invoice>(invoices)? {
        let id = short_text(&invoice.invoice_id, line)?;
        let client = short_text(&invoice.client, line)?;
        let due = date(&invoice.due, line)?;
        let billed_hours = hours(&invoice.hours, line)?;
        let billed = amount(&invoice.amount, &invoice.currency, line)?;
        let matched_hours = worked.remove(id);
        let paid = paid
            .remove(&(invoice.invoice_id.clone(), invoice.currency.clone()))
            .unwrap_or(0);
        let balance = billed - paid;
        let total = format!(
            "{} {} billed, {} paid, {} balance · due {due}",
            invoice.currency,
            money(billed),
            money(paid),
            money(balance)
        );
        let time = matched_hours.map_or_else(
            || "Check missing timesheet entries".to_owned(),
            |worked| {
                format!(
                    "{} hours recorded, {} billed",
                    money(worked),
                    money(billed_hours)
                )
            },
        );
        let _ = writeln!(
            report,
            "\n{id} · {client} (invoice line {line})\n{total}\n{time}"
        );
        unique(&mut facts, id, &format!("{total} · {time}"), line)?;
        if balance > 0 {
            dates.push(DueDate {
                label: format!("{id} payment"),
                on: due.to_string(),
            });
            let _ = writeln!(
                report,
                "Draft to {client}. Could you confirm when {id} will be paid? The remaining balance is {} {}.",
                invoice.currency,
                money(balance)
            );
        }
    }
    for (id, time) in worked {
        let _ = writeln!(
            report,
            "\nTimesheet entry with no invoice · {id} · {} hours",
            money(time)
        );
        facts.insert(format!("Unmatched timesheet · {id}"), money(time));
    }
    for ((id, currency), payment) in paid {
        let _ = writeln!(
            report,
            "\nPayment with no matching invoice and currency · {id} · {currency} {}",
            money(payment)
        );
        facts.insert(
            format!("Unmatched payment · {id} {currency}"),
            money(payment),
        );
    }
    let _ = writeln!(
        report,
        "\nTimesheet SHA-256: {}\nInvoices SHA-256: {}\nPayments SHA-256: {}",
        ArtifactId::of(timesheet),
        ArtifactId::of(invoices),
        ArtifactId::of(payments)
    );
    Ok(Review {
        text: report,
        facts,
        dates,
    })
}

fn hours(value: &str, line: u64) -> io::Result<i128> {
    decimal_cents(value)
        .filter(|time| *time >= 0)
        .map(i128::from)
        .ok_or_else(|| at(line, "Use hours with up to two decimal digits."))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIME: &[u8] = include_bytes!("../../../examples/timesheet.fixture.csv");
    const INVOICES: &[u8] = include_bytes!("../../../examples/invoices.fixture.csv");
    const PAYMENTS: &[u8] = include_bytes!("../../../examples/payments.fixture.csv");

    #[test]
    fn reconciles_partial_payments_and_keeps_unmatched_evidence() {
        let Review {
            text: report,
            facts,
            dates,
        } = reconcile(TIME, INVOICES, PAYMENTS).unwrap();
        assert_eq!(dates.len(), 1);
        assert!(report.contains("USD 400.00 billed, 150.00 paid, 250.00 balance"));
        assert!(report.contains("4.50 hours recorded, 5.00 billed"));
        assert!(report.contains("Timesheet entry with no invoice · INV-14"));
        assert!(report.contains("Payment with no matching invoice and currency · INV-12 · MXN"));
        assert!(report.contains("Draft to Oak Studio"));
        assert!(facts["INV-12"].contains("250.00 balance"));
    }

    #[test]
    fn rejects_duplicate_payments_and_unusable_hours() {
        let invalid = b"invoice_id,hours\nINV-12,-4\n";
        assert!(reconcile(invalid, INVOICES, PAYMENTS).is_err());
        let duplicate = [PAYMENTS, b"PAY-01,INV-12,10,USD\n"].concat();
        assert!(reconcile(TIME, INVOICES, &duplicate).is_err());
    }
}
