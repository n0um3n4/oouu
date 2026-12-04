use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::{NonZeroU8, NonZeroU32};

pub(crate) const MAX_WORKFLOW_TIMEOUT: NonZeroU32 = NonZeroU32::new(86_400).unwrap();

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct StepId(String);

impl StepId {
    pub fn new(value: &str) -> Result<Self, CompileError> {
        let mut bytes = value.bytes();
        if value.len() > 64
            || !bytes.next().is_some_and(|byte| byte.is_ascii_lowercase())
            || !bytes.all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
            })
        {
            return Err(CompileError::InvalidStepId);
        }
        Ok(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetworkMode {
    StrictOffline,
    ConnectorsOnly,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StepKind {
    Tool,
    Agent { max_turns: NonZeroU8 },
    Approval,
    EmailConnector,
}

#[derive(Clone, Debug)]
pub struct Step {
    pub id: StepId,
    pub kind: StepKind,
    pub dependencies: Vec<StepId>,
}

#[derive(Debug)]
pub struct WorkflowV1 {
    pub mode: NetworkMode,
    pub max_agent_turns: NonZeroU8,
    pub timeout_seconds: NonZeroU32,
    pub steps: Vec<Step>,
}

/// A workflow with validated limits, dependencies and static effect constraints.
#[derive(Debug)]
pub struct CompiledWorkflow {
    workflow: WorkflowV1,
    order: Vec<usize>,
}

impl CompiledWorkflow {
    pub fn ordered_steps(&self) -> impl ExactSizeIterator<Item = &Step> {
        self.ordered_indices()
            .map(|index| &self.workflow.steps[index])
    }

    pub(crate) fn ordered_indices(&self) -> impl ExactSizeIterator<Item = usize> + '_ {
        self.order.iter().copied()
    }

    pub fn timeout_seconds(&self) -> NonZeroU32 {
        self.workflow.timeout_seconds
    }

    pub(crate) fn network_mode(&self) -> NetworkMode {
        self.workflow.mode
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum CompileError {
    InvalidStepId,
    InvalidStepCount,
    InvalidLimits,
    DuplicateStep(StepId),
    DuplicateDependency(StepId, StepId),
    UnknownDependency(StepId, StepId),
    Cycle,
    AgentTurnBudget(StepId),
    OfflineConnector(StepId),
    MissingApprovalAncestor(StepId),
}

impl WorkflowV1 {
    pub fn compile(self) -> Result<CompiledWorkflow, CompileError> {
        if !(1..=128).contains(&self.steps.len()) {
            return Err(CompileError::InvalidStepCount);
        }
        if self.max_agent_turns.get() > 64 || self.timeout_seconds > MAX_WORKFLOW_TIMEOUT {
            return Err(CompileError::InvalidLimits);
        }

        let mut positions = BTreeMap::new();
        let mut remaining_turns = self.max_agent_turns.get();
        for (index, step) in self.steps.iter().enumerate() {
            if positions.insert(&step.id, index).is_some() {
                return Err(CompileError::DuplicateStep(step.id.clone()));
            }
            match step.kind {
                StepKind::Agent { max_turns } => {
                    remaining_turns = remaining_turns
                        .checked_sub(max_turns.get())
                        .ok_or_else(|| CompileError::AgentTurnBudget(step.id.clone()))?;
                }
                StepKind::EmailConnector if self.mode == NetworkMode::StrictOffline => {
                    return Err(CompileError::OfflineConnector(step.id.clone()));
                }
                _ => {}
            }
        }

        let mut successors = vec![Vec::new(); self.steps.len()];
        let mut remaining_dependencies = Vec::with_capacity(self.steps.len());
        for (index, step) in self.steps.iter().enumerate() {
            let mut dependencies = BTreeSet::new();
            for dependency in &step.dependencies {
                let Some(&parent) = positions.get(dependency) else {
                    return Err(CompileError::UnknownDependency(
                        step.id.clone(),
                        dependency.clone(),
                    ));
                };
                if !dependencies.insert(parent) {
                    return Err(CompileError::DuplicateDependency(
                        step.id.clone(),
                        dependency.clone(),
                    ));
                }
                successors[parent].push(index);
            }
            remaining_dependencies.push(dependencies.len());
        }

        let mut ready: VecDeque<_> = remaining_dependencies
            .iter()
            .enumerate()
            .filter_map(|(index, &count)| (count == 0).then_some(index))
            .collect();
        let mut has_review_ancestor = vec![false; self.steps.len()];
        let mut order = Vec::with_capacity(self.steps.len());
        while let Some(index) = ready.pop_front() {
            order.push(index);
            let reviewed =
                has_review_ancestor[index] || self.steps[index].kind == StepKind::Approval;
            for &next in &successors[index] {
                has_review_ancestor[next] |= reviewed;
                remaining_dependencies[next] -= 1;
                if remaining_dependencies[next] == 0 {
                    ready.push_back(next);
                }
            }
        }
        if order.len() != self.steps.len() {
            return Err(CompileError::Cycle);
        }

        // Approval ancestry constrains the plan. Submission still needs runtime authorization.
        for (step, reviewed) in self.steps.iter().zip(has_review_ancestor) {
            if step.kind == StepKind::EmailConnector && !reviewed {
                return Err(CompileError::MissingApprovalAncestor(step.id.clone()));
            }
        }
        Ok(CompiledWorkflow {
            workflow: self,
            order,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::StepId;

    #[test]
    fn step_ids_follow_the_fixture_identifier_contract() {
        for id in ["a", "a-2_b", &"a".repeat(64)] {
            assert_eq!(StepId::new(id).unwrap().as_str(), id);
        }
        for id in [
            "",
            "2bad",
            "A",
            "a.b",
            "a/other",
            "a\n",
            "café",
            &"a".repeat(65),
        ] {
            assert!(StepId::new(id).is_err(), "{id:?}");
        }
    }
}
