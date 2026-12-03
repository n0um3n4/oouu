//! Sequential in-memory progress for admitted deterministic fixture steps.

use std::vec::IntoIter;

use serde_json::{Map, Value};

use crate::fixture::{CompiledFixture, FixtureNode};
use crate::workflow::{NetworkMode, StepId};

#[derive(Debug, Eq, PartialEq)]
pub enum AdmissionError {
    RequiresStrictOffline,
    UnsupportedStep(StepId),
    ToolNotAllowed(StepId),
}

#[derive(Debug)]
pub struct ToolPlan<'fixture> {
    calls: Vec<ToolCall<'fixture>>,
}

#[derive(Debug)]
pub struct ToolCall<'fixture> {
    pub step: &'fixture StepId,
    pub tool: &'fixture str,
    pub inputs: &'fixture Map<String, Value>,
}

impl<'fixture> ToolPlan<'fixture> {
    /// The trusted caller supplies the deterministic tools it is willing to dispatch.
    pub fn admit(
        fixture: &'fixture CompiledFixture,
        allowed_tools: &[&str],
    ) -> Result<Self, AdmissionError> {
        if fixture.plan().network_mode() != NetworkMode::StrictOffline {
            return Err(AdmissionError::RequiresStrictOffline);
        }
        let calls = fixture
            .plan()
            .ordered_steps()
            .zip(fixture.ordered_fixture_nodes())
            .map(|(step, node)| {
                let FixtureNode::Tool { tool, inputs, .. } = node else {
                    return Err(AdmissionError::UnsupportedStep(step.id.clone()));
                };
                if !allowed_tools.contains(&tool.as_str()) {
                    return Err(AdmissionError::ToolNotAllowed(step.id.clone()));
                }
                Ok(ToolCall {
                    step: &step.id,
                    tool,
                    inputs,
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { calls })
    }

    pub fn start(self) -> RunState<'fixture> {
        RunState::advance(self.calls.into_iter())
    }
}

/// The ready step must be consumed before the next step can be obtained.
#[must_use]
#[derive(Debug)]
pub enum RunState<'fixture> {
    Ready(ReadyTool<'fixture>),
    Succeeded,
    Failed { step: &'fixture StepId },
}

impl<'fixture> RunState<'fixture> {
    fn advance(mut remaining: IntoIter<ToolCall<'fixture>>) -> Self {
        match remaining.next() {
            Some(call) => Self::Ready(ReadyTool { call, remaining }),
            None => Self::Succeeded,
        }
    }
}

#[must_use]
#[derive(Debug)]
pub struct ReadyTool<'fixture> {
    call: ToolCall<'fixture>,
    remaining: IntoIter<ToolCall<'fixture>>,
}

impl<'fixture> ReadyTool<'fixture> {
    pub fn call(&self) -> &ToolCall<'fixture> {
        &self.call
    }

    pub fn record_success(self) -> RunState<'fixture> {
        RunState::advance(self.remaining)
    }

    pub fn record_failure(self) -> RunState<'fixture> {
        RunState::Failed {
            step: self.call.step,
        }
    }
}
