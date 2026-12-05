use std::collections::BTreeMap;
use std::{fmt, io};

use serde::{Deserialize, Serialize};

use super::{Compiled, DueDate, Operation, PortType, Review};
use crate::sales_summary::{MAX_SNAPSHOT_BYTES, SalesRows, SalesSummary};
use crate::spending::Statement;

#[derive(Debug)]
pub struct InputFile {
    kind: PortType,
    bytes: Vec<u8>,
}

impl InputFile {
    pub fn new(kind: PortType, bytes: Vec<u8>) -> Result<Self, RunError> {
        if !kind.is_file() || bytes.is_empty() || bytes.len() > MAX_SNAPSHOT_BYTES {
            return Err(RunError::Input(
                "Choose a supported file up to 1 MiB.".into(),
            ));
        }
        Ok(Self { kind, bytes })
    }
}

#[derive(Debug)]
pub enum RunError {
    Input(String),
    Step { name: String, error: io::Error },
    Cancelled,
    Connection,
}

impl fmt::Display for RunError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(message) => out.write_str(message),
            Self::Step { name, error } => write!(out, "{name} could not finish. {error}"),
            Self::Cancelled => out.write_str("The task was cancelled."),
            Self::Connection => out.write_str("A connection could not be used."),
        }
    }
}

impl std::error::Error for RunError {}

#[derive(Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct RunOutput {
    pub name: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub facts: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dates: Vec<DueDate>,
}

#[derive(Debug)]
pub struct Admitted {
    workflow: Compiled,
    files: BTreeMap<String, InputFile>,
}

enum Value {
    File(InputFile),
    Rows(SalesRows),
    Summary(SalesSummary),
    Text(String),
    Reviewed(Review),
}

impl Compiled {
    pub fn admit(self, files: BTreeMap<String, InputFile>) -> Result<Admitted, RunError> {
        if self.graph.inputs.len() != files.len() {
            return Err(RunError::Input("Choose one file for each input.".into()));
        }
        for input in &self.graph.inputs {
            if !files
                .get(&input.name)
                .is_some_and(|file| file.kind == input.kind)
            {
                return Err(RunError::Input(format!(
                    "Choose a {} file for {}.",
                    input.kind.name(),
                    input.name
                )));
            }
        }
        Ok(Admitted {
            workflow: self,
            files,
        })
    }
}

impl Admitted {
    pub fn execute(
        self,
        mut xlsx_summary: impl FnMut(&[u8]) -> io::Result<SalesSummary>,
        mut progress: impl FnMut(&str, &str) -> bool,
    ) -> Result<Vec<RunOutput>, RunError> {
        let mut values = self
            .files
            .into_iter()
            .map(|(key, file)| (key, Value::File(file)))
            .collect::<BTreeMap<_, _>>();
        for index in self.workflow.order {
            let node = &self.workflow.graph.steps[index];
            let spec = node.op.spec();
            if !progress(&node.name, spec.label) {
                return Err(RunError::Cancelled);
            }
            let inputs = spec
                .inputs
                .iter()
                .map(|port| {
                    values
                        .get(&node.args[port.name])
                        .ok_or(RunError::Connection)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let result = match (node.op, inputs.as_slice()) {
                (Operation::Summarize, [Value::File(file)]) if file.kind == PortType::Xlsx => {
                    xlsx_summary(&file.bytes).map(Value::Summary)
                }
                (Operation::Summarize, [Value::File(file)]) => {
                    SalesSummary::summarize_csv(&file.bytes).map(Value::Summary)
                }
                (Operation::Read, [Value::File(file)]) => {
                    SalesRows::read(&file.bytes).map(Value::Rows)
                }
                (Operation::Report, [Value::Summary(summary)]) => {
                    Ok(Value::Text(summary.render_text()))
                }
                (Operation::Draft, [Value::Summary(summary)]) => Ok(Value::Text(format!(
                    "Subject: Sales summary\n\n{}",
                    summary.prepare_email_draft().body(),
                ))),
                (Operation::FilterPositive, [Value::Rows(rows)]) => {
                    Ok(Value::Rows(rows.positive()))
                }
                (Operation::GroupCurrency, [Value::Rows(rows)]) => {
                    rows.group_currency().map(Value::Text)
                }
                (Operation::ReviewSpending, [Value::File(file)]) => {
                    let options = node.spending.clone().unwrap_or_default();
                    Statement::read(&file.bytes, &options)
                        .map(|statement| Value::Reviewed(statement.review()))
                }
                (Operation::PlanFamilyWeek, [Value::File(calendar), Value::File(notes)]) => {
                    crate::family::plan(&calendar.bytes, &notes.bytes).map(Value::Reviewed)
                }
                (Operation::Bills, [Value::File(file)]) => {
                    crate::household::bills(&file.bytes).map(Value::Reviewed)
                }
                (Operation::Maintenance, [Value::File(file)]) => {
                    crate::household::maintenance(&file.bytes).map(Value::Reviewed)
                }
                (Operation::Pantry, [Value::File(file)]) => {
                    crate::demos::meals::pantry_review(&file.bytes).map(Value::Reviewed)
                }
                (Operation::Returns, [Value::File(receipts), Value::File(policies)]) => {
                    crate::demos::returns::receipt_review(&receipts.bytes, &policies.bytes)
                        .map(Value::Reviewed)
                }
                (
                    Operation::Freelance,
                    [
                        Value::File(times),
                        Value::File(invoices),
                        Value::File(payments),
                    ],
                ) => crate::freelancer::reconcile(&times.bytes, &invoices.bytes, &payments.bytes)
                    .map(Value::Reviewed),
                _ => return Err(RunError::Connection),
            }
            .map_err(|error| RunError::Step {
                name: spec.label.into(),
                error,
            })?;
            values.insert(format!("{}.{}", node.name, spec.output), result);
        }
        self.workflow
            .graph
            .outputs
            .into_iter()
            .map(|(name, source)| {
                let (text, facts, dates) = match values.get(&source) {
                    Some(Value::Text(text)) => (text.clone(), BTreeMap::new(), Vec::new()),
                    Some(Value::Reviewed(review)) => (
                        review.text.clone(),
                        review.facts.clone(),
                        review.dates.clone(),
                    ),
                    _ => return Err(RunError::Connection),
                };
                Ok(RunOutput {
                    name,
                    text,
                    facts,
                    dates,
                })
            })
            .collect()
    }
}
