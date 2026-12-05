use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::io;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::{Date, Duration};

use super::{Source, Task, invalid, schedule};

pub(super) struct Returns;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    id: String,
    shop: String,
    item: String,
    purchase_date: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policies {
    as_of: String,
    shops: Vec<Policy>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    shop: String,
    return_days: Option<u16>,
    warranty_days: Option<u16>,
    required_documents: Vec<String>,
}

pub(super) struct SourceRecords<'a> {
    receipts: Vec<(Receipt, u64)>,
    policy: Policies,
    receipt_name: &'a str,
    policy_name: &'a str,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Deadline {
    Open { through: String },
    Expired { through: String },
    NeedsConfirmation,
}

pub(super) struct CheckedReturns {
    as_of: Date,
    items: Vec<Value>,
}

impl Task for Returns {
    type Read<'input> = SourceRecords<'input>;
    type Verified<'input> = CheckedReturns;

    fn read<'a>(inputs: &[Source<'a>]) -> io::Result<Self::Read<'a>> {
        let [receipts, policies] = inputs else {
            return Err(invalid("expected receipts and the policy snapshot"));
        };
        let policy = serde_json::from_str(policies.text)?;
        let mut csv = csv::Reader::from_reader(receipts.text.as_bytes());
        let headers = csv.headers()?.clone();
        let mut rows = Vec::new();
        for record in csv.records() {
            let record = record?;
            let line = record
                .position()
                .ok_or_else(|| invalid("missing receipt row position"))?
                .line();
            rows.push((record.deserialize(Some(&headers))?, line));
        }
        Ok(SourceRecords {
            receipts: rows,
            policy,
            receipt_name: receipts.name,
            policy_name: policies.name,
        })
    }

    fn verify(input: Self::Read<'_>) -> io::Result<Self::Verified<'_>> {
        let as_of = schedule::date(&input.policy.as_of)?;
        let mut shops = BTreeMap::new();
        for policy in &input.policy.shops {
            if shops.insert(&policy.shop, policy).is_some() {
                return Err(invalid("duplicate shop policy"));
            }
        }
        let mut ids = BTreeSet::new();
        let mut items = Vec::new();
        for (receipt, line) in input.receipts {
            let purchase = schedule::date(&receipt.purchase_date)?;
            if purchase > as_of || !ids.insert(receipt.id.clone()) {
                return Err(invalid("receipt is duplicated or dated after the snapshot"));
            }
            let policy = shops.get(&receipt.shop).copied();
            let return_by = deadline(
                as_of,
                purchase,
                policy.and_then(|policy| policy.return_days),
            )?;
            let warranty = deadline(
                as_of,
                purchase,
                policy.and_then(|policy| policy.warranty_days),
            )?;
            items.push(json!({
                "item": receipt.item, "receipt": receipt.id, "shop": receipt.shop,
                "return": return_by, "warranty": warranty,
                "required_documents": policy.map(|policy| &policy.required_documents),
                "receipt_source": {"file": input.receipt_name, "line": line},
                "policy_source": policy.map(|policy| json!({"file": input.policy_name, "shop": policy.shop})),
            }));
        }
        Ok(CheckedReturns { as_of, items })
    }

    fn present(review: Self::Verified<'_>) -> Value {
        json!({"as_of": review.as_of.to_string(), "items": review.items})
    }
}

fn deadline(as_of: Date, purchase: Date, days: Option<u16>) -> io::Result<Deadline> {
    let Some(days) = days else {
        return Ok(Deadline::NeedsConfirmation);
    };
    let through = purchase
        .checked_add(Duration::days(i64::from(days)))
        .ok_or_else(|| invalid("policy deadline is outside supported dates"))?;
    if as_of <= through {
        Ok(Deadline::Open {
            through: through.to_string(),
        })
    } else {
        Ok(Deadline::Expired {
            through: through.to_string(),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyRow {
    shop: String,
    return_days: Option<u16>,
    warranty_days: Option<u16>,
    required_documents: String,
}

pub(crate) fn receipt_review(receipts: &[u8], policies: &[u8]) -> io::Result<crate::oouu::Review> {
    use crate::artifact::ArtifactId;
    use crate::household::{at, csv_rows, short_text, unique};
    use crate::oouu::{DueDate, Review};

    let mut rules = BTreeMap::new();
    for (line, policy) in csv_rows::<PolicyRow>(policies)? {
        short_text(&policy.shop, line)?;
        short_text(&policy.required_documents, line)?;
        if rules.insert(policy.shop.clone(), (line, policy)).is_some() {
            return Err(at(line, "List each shop policy once."));
        }
    }
    let mut report = String::from("Returns and warranties\n");
    let mut facts = BTreeMap::new();
    let mut dates = Vec::new();
    for (line, receipt) in csv_rows::<Receipt>(receipts)? {
        let id = short_text(&receipt.id, line)?;
        let item = short_text(&receipt.item, line)?;
        let shop = short_text(&receipt.shop, line)?;
        let purchased = schedule::date(&receipt.purchase_date)
            .map_err(|_| at(line, "Use a purchase date as YYYY-MM-DD."))?;
        let rule = rules.get(shop);
        let optional_day = |days| -> io::Result<Option<String>> {
            match deadline(purchased, purchased, days)? {
                Deadline::Open { through } | Deadline::Expired { through } => Ok(Some(through)),
                Deadline::NeedsConfirmation => Ok(None),
            }
        };
        let return_by = optional_day(rule.and_then(|(_, policy)| policy.return_days))?;
        let warranty = optional_day(rule.and_then(|(_, policy)| policy.warranty_days))?;
        for (kind, day) in [("return", &return_by), ("warranty", &warranty)] {
            if let Some(on) = day {
                dates.push(DueDate {
                    label: format!("{item} {kind} · {id}"),
                    on: on.clone(),
                });
            }
        }
        let return_text = return_by.as_deref().unwrap_or("Check the store policy");
        let warranty_text = warranty.as_deref().unwrap_or("Check the store policy");
        let status =
            format!("{item} · Return through {return_text} · Warranty through {warranty_text}");
        unique(&mut facts, id, &status, line)?;
        let _ = writeln!(
            report,
            "\n{status}\nReceipt {id}, {shop} (receipt line {line})"
        );
        if let Some((policy_line, policy)) = rule {
            let _ = writeln!(
                report,
                "Bring {} (policy line {policy_line})",
                policy.required_documents
            );
        }
        let _ = writeln!(
            report,
            "Draft to {shop}. Hello, I'd like to check my options for {item}. My receipt is {id}."
        );
    }
    let _ = writeln!(
        report,
        "\nReceipts SHA-256: {}\nPolicies SHA-256: {}",
        ArtifactId::of(receipts),
        ArtifactId::of(policies)
    );
    Ok(Review {
        text: report,
        facts,
        dates,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ties_deadlines_and_a_draft_to_receipts_and_policies() {
        let receipt = b"id,shop,item,purchase_date\n123,Harbor Shop,Lamp,2026-12-01\n";
        let policy = include_bytes!("../../../../examples/return-policy.fixture.csv");
        let crate::oouu::Review {
            text: report,
            facts,
            dates,
        } = receipt_review(receipt, policy).unwrap();
        assert_eq!(dates.len(), 2);
        assert!(report.contains("Return through 2026-12-31"));
        assert!(report.contains("policy line 2"));
        assert!(report.contains("My receipt is 123."));
        assert!(facts["123"].contains("Lamp"));
        let other = b"id,shop,item,purchase_date\n123,A different shop,Lamp,2026-12-01\n";
        assert!(
            receipt_review(other, policy)
                .unwrap()
                .text
                .contains("Check the store policy")
        );
        assert!(
            receipt_review(
                b"id,shop,item,purchase_date\n123,Harbor Shop,Lamp,missing\n",
                policy
            )
            .is_err()
        );
        let twice = format!(
            "{}Harbor Shop,30,365,Receipt\n",
            std::str::from_utf8(policy).unwrap()
        );
        assert!(receipt_review(receipt, twice.as_bytes()).is_err());
    }

    #[test]
    fn deadline_is_inclusive_and_date_overflow_is_rejected() {
        let purchase = schedule::date("2026-12-01").unwrap();
        let last_day = schedule::date("2026-12-20").unwrap();
        assert!(matches!(
            deadline(last_day, purchase, Some(19)).unwrap(),
            Deadline::Open { .. }
        ));
        assert!(matches!(
            deadline(last_day, purchase, Some(18)).unwrap(),
            Deadline::Expired { .. }
        ));
        assert!(deadline(last_day, Date::MAX, Some(1)).is_err());
    }
}
