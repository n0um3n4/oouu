use std::collections::{BTreeMap, BTreeSet};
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

#[cfg(test)]
mod tests {
    use super::*;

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
