use std::collections::BTreeMap;
use std::io;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::{Date, macros::format_description};

use super::{Source, Task, invalid, money};

pub(super) struct Spending;

#[derive(Debug, Deserialize, Eq, PartialEq)]
struct ExportedRow {
    transaction_id: String,
    date: String,
    merchant: String,
    category: String,
    currency: String,
    amount: String,
}

#[derive(Serialize)]
struct Origin<'a> {
    file: &'a str,
    line: u64,
}

pub(super) struct Transaction<'a> {
    row: ExportedRow,
    origin: Origin<'a>,
    month: String,
    minor_units: i64,
}

#[derive(Default)]
struct MonthlyTotal<'a> {
    net: i64,
    categories: BTreeMap<&'a str, i64>,
}

pub(super) struct CheckedSpending {
    months: Vec<Value>,
    review: Vec<Value>,
}

impl Task for Spending {
    type Read<'input> = BTreeMap<String, Vec<Transaction<'input>>>;
    type Verified<'input> = CheckedSpending;

    fn read<'a>(inputs: &[Source<'a>]) -> io::Result<Self::Read<'a>> {
        let mut by_id = BTreeMap::<_, Vec<_>>::new();
        for input in inputs {
            let mut csv = csv::Reader::from_reader(input.text.as_bytes());
            let headers = csv.headers()?.clone();
            if !headers.iter().eq([
                "transaction_id",
                "date",
                "merchant",
                "category",
                "currency",
                "amount",
            ]) {
                return Err(invalid("unexpected statement CSV headers"));
            }
            for record in csv.records() {
                let record = record?;
                let row: ExportedRow = record.deserialize(Some(&headers))?;
                if row.transaction_id.is_empty()
                    || row.merchant.is_empty()
                    || !matches!(row.currency.as_str(), "MXN" | "USD")
                {
                    return Err(invalid(
                        "statement needs a transaction ID, merchant, and supported currency",
                    ));
                }
                let date = Date::parse(&row.date, format_description!("[year]-[month]-[day]"))
                    .map_err(|_| invalid("statement date must be a valid ISO date"))?;
                let month = format!("{:04}-{:02}", date.year(), u8::from(date.month()));
                let minor_units = money::cents(&row.amount).ok_or_else(|| {
                    invalid("statement amount must be a bounded two-place decimal")
                })?;
                let line = record
                    .position()
                    .ok_or_else(|| invalid("missing statement row position"))?
                    .line();
                by_id
                    .entry(row.transaction_id.clone())
                    .or_default()
                    .push(Transaction {
                        row,
                        origin: Origin {
                            file: input.name,
                            line,
                        },
                        month,
                        minor_units,
                    });
            }
        }
        Ok(by_id)
    }

    fn verify(by_id: Self::Read<'_>) -> io::Result<Self::Verified<'_>> {
        let mut grouped = BTreeMap::<_, MonthlyTotal<'_>>::new();
        let mut review = Vec::new();
        for (id, copies) in &by_id {
            let [first, others @ ..] = copies.as_slice() else {
                continue;
            };
            let sources: Vec<_> = copies.iter().map(|copy| &copy.origin).collect();
            if others.iter().any(|copy| copy.row != first.row) {
                review.push(json!({"reason": "conflicting_exports", "transaction_id": id, "sources": sources}));
                continue;
            }
            if !others.is_empty() {
                review.push(json!({"reason": "overlapping_export", "transaction_id": id, "sources": sources}));
            }
            let category = if first.row.category.is_empty() {
                review.push(
                    json!({"reason": "missing_category", "transaction_id": id, "sources": sources}),
                );
                "Uncategorized"
            } else {
                &first.row.category
            };
            let total = grouped
                .entry((&first.row.currency, &first.month))
                .or_default();
            checked_add(&mut total.net, first.minor_units)?;
            checked_add(
                total.categories.entry(category).or_default(),
                first.minor_units,
            )?;
        }
        let mut previous = BTreeMap::new();
        let mut months = Vec::new();
        for ((currency, month), totals) in grouped {
            let change = previous.insert(currency, (month, totals.net))
                .map(|(previous_month, earlier)| {
                    totals.net.checked_sub(earlier)
                        .map(|delta| json!({"previous_month": previous_month, "minor": delta.to_string()}))
                        .ok_or_else(|| invalid("monthly change exceeds minor-unit limits"))
                }).transpose()?;
            let categories: Vec<_> = totals
                .categories
                .into_iter()
                .map(|(name, amount)| json!({"category": name, "minor": amount.to_string()}))
                .collect();
            months.push(json!({
                "currency": currency, "month": month, "net_minor": totals.net.to_string(),
                "change": change, "categories": categories,
            }));
        }
        Ok(CheckedSpending { months, review })
    }

    fn present(CheckedSpending { months, review }: Self::Verified<'_>) -> Value {
        json!({"minor_unit_scale": 2, "months": months, "review": review})
    }
}

fn checked_add(total: &mut i64, amount: i64) -> io::Result<()> {
    *total = total
        .checked_add(amount)
        .ok_or_else(|| invalid("spending total exceeds minor-unit limits"))?;
    Ok(())
}
