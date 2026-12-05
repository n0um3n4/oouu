//! Versioned, typed, local workflow scripts and their visual representation.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::{NonZeroU8, NonZeroU32};

use crate::spending::SpendingOptions;
use serde::{Deserialize, Serialize};

mod execution;
mod source;
pub use execution::{Admitted, InputFile, RunError, RunOutput};
mod review;
pub use review::DueDate;
pub(crate) use review::Review;

pub const MAX_SOURCE_BYTES: usize = 24 * 1024;

use crate::workflow::{CompileError, NetworkMode, Step, StepId, StepKind, WorkflowV1};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PortType {
    Csv,
    Xlsx,
    Txt,
    Ics,
    Rows,
    Summary,
    Text,
}

impl PortType {
    pub fn name(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Xlsx => "xlsx",
            Self::Txt => "txt",
            Self::Ics => "ics",
            Self::Rows => "rows",
            Self::Summary => "summary",
            Self::Text => "text",
        }
    }

    pub fn is_file(self) -> bool {
        self.suffix().is_some()
    }

    pub fn suffix(self) -> Option<&'static str> {
        match self {
            Self::Csv => Some(".csv"),
            Self::Xlsx => Some(".xlsx"),
            Self::Txt => Some(".txt"),
            Self::Ics => Some(".ics"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Operation {
    #[serde(rename = "sales.summarize")]
    Summarize,
    #[serde(rename = "sales.report")]
    Report,
    #[serde(rename = "sales.draft")]
    Draft,
    #[serde(rename = "sales.read")]
    Read,
    #[serde(rename = "sales.filter-positive")]
    FilterPositive,
    #[serde(rename = "sales.group-currency")]
    GroupCurrency,
    #[serde(rename = "spending.review")]
    ReviewSpending,
    #[serde(rename = "family.plan-week")]
    PlanFamilyWeek,
    #[serde(rename = "household.review-bills")]
    Bills,
    #[serde(rename = "household.review-maintenance")]
    Maintenance,
    #[serde(rename = "household.plan-meals")]
    Pantry,
    #[serde(rename = "household.review-returns")]
    Returns,
    #[serde(rename = "freelance.reconcile")]
    Freelance,
}

#[derive(Clone, Debug, Serialize)]
pub struct OperationInput {
    pub name: &'static str,
    pub accepts: &'static [PortType],
}

#[derive(Clone, Debug, Serialize)]
pub struct OperationSpec {
    pub op: Operation,
    pub name: &'static str,
    pub label: &'static str,
    pub inputs: Vec<OperationInput>,
    pub output: &'static str,
    pub produces: PortType,
}

impl Operation {
    pub fn specs() -> [OperationSpec; 13] {
        [
            Self::Summarize,
            Self::Report,
            Self::Draft,
            Self::Read,
            Self::FilterPositive,
            Self::GroupCurrency,
            Self::ReviewSpending,
            Self::PlanFamilyWeek,
            Self::Bills,
            Self::Maintenance,
            Self::Pantry,
            Self::Returns,
            Self::Freelance,
        ]
        .map(Self::spec)
    }

    fn spec(self) -> OperationSpec {
        use PortType::{Csv, Ics, Rows, Summary, Text, Txt, Xlsx};
        let port = |name, accepts| OperationInput { name, accepts };
        let (name, label, inputs, output, produces) = match self {
            Self::Summarize => (
                "sales.summarize",
                "Summarize sales",
                vec![port("file", &[Csv, Xlsx])],
                "summary",
                Summary,
            ),
            Self::Report => (
                "sales.report",
                "Write sales report",
                vec![port("summary", &[Summary])],
                "text",
                Text,
            ),
            Self::Draft => (
                "sales.draft",
                "Prepare email draft",
                vec![port("summary", &[Summary])],
                "text",
                Text,
            ),
            Self::Read => (
                "sales.read",
                "Read sales rows",
                vec![port("file", &[Csv])],
                "rows",
                Rows,
            ),
            Self::FilterPositive => (
                "sales.filter-positive",
                "Keep positive sales",
                vec![port("rows", &[Rows])],
                "rows",
                Rows,
            ),
            Self::GroupCurrency => (
                "sales.group-currency",
                "Group totals by currency",
                vec![port("rows", &[Rows])],
                "text",
                Text,
            ),
            Self::ReviewSpending => (
                "spending.review",
                "Check spending",
                vec![port("file", &[Csv])],
                "text",
                Text,
            ),
            Self::PlanFamilyWeek => (
                "family.plan-week",
                "Check the family week",
                vec![port("calendar", &[Ics]), port("notes", &[Txt])],
                "text",
                Text,
            ),
            Self::Bills => (
                "household.review-bills",
                "Check bills and renewals",
                vec![port("file", &[Csv])],
                "text",
                Text,
            ),
            Self::Maintenance => (
                "household.review-maintenance",
                "Check home maintenance",
                vec![port("file", &[Csv])],
                "text",
                Text,
            ),
            Self::Pantry => (
                "household.plan-meals",
                "Plan meals from the pantry",
                vec![port("pantry", &[Csv])],
                "text",
                Text,
            ),
            Self::Returns => (
                "household.review-returns",
                "Check returns and warranties",
                vec![port("receipts", &[Csv]), port("policies", &[Csv])],
                "text",
                Text,
            ),
            Self::Freelance => (
                "freelance.reconcile",
                "Reconcile invoices and time",
                vec![
                    port("timesheet", &[Csv]),
                    port("invoices", &[Csv]),
                    port("payments", &[Csv]),
                ],
                "text",
                Text,
            ),
        };
        OperationSpec {
            op: self,
            name,
            label,
            inputs,
            output,
            produces,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FileInput {
    pub name: String,
    pub kind: PortType,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub name: String,
    pub op: Operation,
    pub args: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spending: Option<SpendingOptions>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    pub name: String,
    pub inputs: Vec<FileInput>,
    pub steps: Vec<Node>,
    pub outputs: BTreeMap<String, String>,
}

#[derive(Debug)]
pub struct Diagnostic {
    pub line: Option<usize>,
    pub message: String,
}

impl Diagnostic {
    fn graph(message: impl Into<String>) -> Self {
        Self {
            line: None,
            message: message.into(),
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(line) = self.line {
            write!(out, "Line {line}. ")?;
        }
        out.write_str(&self.message)
    }
}

impl std::error::Error for Diagnostic {}

/// Contains only connections that resolved and matched the catalog's types.
#[derive(Debug)]
pub struct Compiled {
    graph: Graph,
    order: Vec<usize>,
}

impl Compiled {
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    pub fn ordered_steps(&self) -> impl ExactSizeIterator<Item = &Node> {
        self.order.iter().map(|&index| &self.graph.steps[index])
    }
}

impl Graph {
    pub fn compile(self) -> Result<Compiled, Diagnostic> {
        if !(1..=8).contains(&self.inputs.len())
            || !(1..=32).contains(&self.steps.len())
            || !(1..=8).contains(&self.outputs.len())
        {
            return Err(Diagnostic::graph(
                "Use 1 to 8 file inputs, 1 to 32 steps, and 1 to 8 results.",
            ));
        }
        identifier(&self.name)?;
        let mut names = BTreeSet::new();
        let mut sources = BTreeMap::new();
        for input in &self.inputs {
            add_name(&mut names, &input.name)?;
            if !input.kind.is_file() {
                return Err(Diagnostic::graph("Choose a supported file type."));
            }
            sources.insert(input.name.clone(), (input.kind, None));
        }
        for node in &self.steps {
            let id = add_name(&mut names, &node.name)?;
            let spec = node.op.spec();
            sources.insert(
                format!("{}.{}", node.name, spec.output),
                (spec.produces, Some(id)),
            );
        }
        let mut steps = Vec::with_capacity(self.steps.len());
        for node in &self.steps {
            let spec = node.op.spec();
            if let Some(options) = &node.spending {
                if node.op != Operation::ReviewSpending {
                    return Err(Diagnostic::graph(
                        "Spending settings belong to a Check spending step.",
                    ));
                }
                options
                    .validate()
                    .map_err(|error| Diagnostic::graph(error.to_string()))?;
            }
            let mut dependencies = Vec::new();
            for port in &spec.inputs {
                let Some(source) = node
                    .args
                    .get(port.name)
                    .filter(|_| node.args.len() == spec.inputs.len())
                else {
                    return Err(Diagnostic::graph(format!(
                        "Connect {} on {}.",
                        port.name, node.name
                    )));
                };
                let (kind, dependency) = sources.get(source).ok_or_else(|| {
                    Diagnostic::graph(format!("{} uses an unknown source.", node.name))
                })?;
                if !port.accepts.contains(kind) {
                    return Err(Diagnostic::graph(format!(
                        "{} needs a different input type.",
                        node.name
                    )));
                }
                dependencies.extend(dependency.iter().cloned());
            }
            steps.push(Step {
                id: identifier(&node.name)?,
                kind: StepKind::Tool,
                dependencies,
            });
        }
        for (name, source) in &self.outputs {
            identifier(name)?;
            if !sources
                .get(source)
                .is_some_and(|(kind, _)| *kind == PortType::Text)
            {
                return Err(Diagnostic::graph(format!(
                    "Connect {name} to a text result."
                )));
            }
        }
        let workflow = WorkflowV1 {
            mode: NetworkMode::StrictOffline,
            max_agent_turns: NonZeroU8::MIN,
            timeout_seconds: NonZeroU32::new(120).unwrap(),
            steps,
        }
        .compile()
        .map_err(|error| {
            Diagnostic::graph(match error {
                CompileError::Cycle => "A connection loops back to an earlier step.",
                _ => "The steps could not be ordered.",
            })
        })?;
        let order = workflow.ordered_indices().collect();
        Ok(Compiled { graph: self, order })
    }
}

fn identifier(value: &str) -> Result<StepId, Diagnostic> {
    StepId::new(value).map_err(|_| Diagnostic::graph(
        "Names need a lowercase letter first, followed by lowercase letters, digits, hyphens or underscores.",
    ))
}

fn add_name<'a>(names: &mut BTreeSet<&'a str>, value: &'a str) -> Result<StepId, Diagnostic> {
    let id = identifier(value)?;
    if !names.insert(value) {
        return Err(Diagnostic::graph(format!(
            "{value} is used more than once."
        )));
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn graph() -> Graph {
        serde_json::from_value(json!({
            "name": "sales",
            "inputs": [{"name": "orders", "kind": "csv"}],
            "steps": [
                {"name": "view", "op": "sales.report", "args": {"summary": "sales.summary"}},
                {"name": "sales", "op": "sales.summarize", "args": {"file": "orders"}},
            ],
            "outputs": {"result": "view.text"},
        }))
        .unwrap()
    }

    #[test]
    fn orders_typed_connections_and_checks_the_results() {
        let plan = graph().compile().unwrap();
        assert_eq!(
            plan.ordered_steps()
                .map(|node| node.name.as_str())
                .collect::<Vec<_>>(),
            ["sales", "view"]
        );
        assert_eq!(plan.graph().inputs[0].kind.name(), "csv");
        assert_eq!(Operation::specs().len(), 13);
    }

    #[test]
    fn rejects_disconnected_incompatible_or_ambiguous_graphs() {
        for value in ["missing.summary", "orders"] {
            let mut draft = graph();
            draft.steps[0].args.insert("summary".into(), value.into());
            assert!(draft.compile().is_err());
        }
        let mut draft = graph();
        draft.steps[0].args.clear();
        assert!(draft.compile().is_err());
        let mut draft = graph();
        draft.steps[1].name = "orders".into();
        assert!(draft.compile().is_err());
        let mut draft = graph();
        draft.steps[1].name = "!".into();
        assert!(draft.compile().is_err());
        let mut draft = graph();
        draft
            .outputs
            .insert("result".into(), "sales.summary".into());
        assert!(draft.compile().is_err());
        let mut draft = graph();
        draft.inputs[0].kind = PortType::Rows;
        assert!(draft.compile().is_err());
    }
}
