use std::collections::BTreeMap;
use std::io;

use serde::Serialize;
use serde_json::{Value, json};

use super::{Source, Task, invalid, money};

pub(super) struct Quotes;

#[derive(Serialize)]
pub(super) struct Quote<'a> {
    provider: &'a str,
    scope: &'a str,
    disposal: Option<&'a str>,
    timeline: &'a str,
    total_minor: String,
    source_lines: [usize; 2],
    #[serde(skip)]
    amounts: [i64; 3],
}

impl Task for Quotes {
    type Read<'input> = Vec<Quote<'input>>;
    type Verified<'input> = (Vec<Quote<'input>>, Vec<String>);

    fn read<'a>(inputs: &[Source<'a>]) -> io::Result<Self::Read<'a>> {
        let [source] = inputs else {
            return Err(invalid("comparison expects one pasted document"));
        };
        let mut first_line = 1;
        source
            .text
            .trim_end()
            .split("\n\n")
            .map(|block| {
                let mut lines = block.lines();
                let provider = lines
                    .next()
                    .ok_or_else(|| invalid("quote has no provider"))?;
                let mut fields = BTreeMap::new();
                for line in lines {
                    let (label, text) = line
                        .split_once(": ")
                        .ok_or_else(|| invalid("quote field has no label"))?;
                    if text.trim().is_empty() || fields.insert(label, text).is_some() {
                        return Err(invalid("quote has a blank or repeated field"));
                    }
                }
                let field = |key| {
                    fields
                        .get(key)
                        .copied()
                        .ok_or_else(|| invalid("quote field is missing"))
                };
                let amount = |key| {
                    money::cents(field(key)?)
                        .filter(|value| *value >= 0)
                        .ok_or_else(|| invalid("quote amounts must be nonnegative MXN decimals"))
                };
                let amounts = [amount("Subtotal")?, amount("Tax")?, amount("Total")?];
                let last_line = first_line + block.lines().count() - 1;
                let quote = Quote {
                    provider,
                    scope: field("Work")?,
                    disposal: fields.get("Disposal").copied(),
                    timeline: field("Timeline")?,
                    total_minor: amounts[2].to_string(),
                    source_lines: [first_line, last_line],
                    amounts,
                };
                first_line = last_line + 2;
                Ok(quote)
            })
            .collect()
    }

    fn verify(quotes: Self::Read<'_>) -> io::Result<Self::Verified<'_>> {
        let [first, _, ..] = quotes.as_slice() else {
            return Err(invalid("comparison requires at least two quotes"));
        };
        let mut questions = Vec::new();
        for quote in &quotes {
            let [subtotal, tax, total] = quote.amounts;
            if subtotal.checked_add(tax) != Some(total) {
                questions.push(format!(
                    "{} — can you confirm the listed total?",
                    quote.provider
                ));
            }
            if quote.disposal.is_none() {
                questions.push(format!("{} — is disposal included?", quote.provider));
            }
            if quote.scope != first.scope {
                questions.push(format!(
                    "{} — can you quote the same work as {}?",
                    quote.provider, first.provider
                ));
            }
        }
        Ok((quotes, questions))
    }

    fn present((quotes, questions): Self::Verified<'_>) -> Value {
        json!({ "currency": "MXN", "minor_unit_scale": 2, "quotes": quotes, "questions": questions })
    }
}
