//! Bounded JSON input for the versioned blueprint fixture contract.

use std::num::{NonZeroU8, NonZeroU32};

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::workflow::{
    CompileError, CompiledWorkflow, NetworkMode, Step, StepId, StepKind, WorkflowV1,
};

pub const MAX_FIXTURE_BYTES: usize = 64 * 1024;
pub const REVIEWED_SALES_PREVIEW: &[u8] = include_bytes!("../../../quality/demo-result.json");

#[derive(Debug)]
pub enum LoadError {
    TooLarge,
    Json(serde_json::Error),
    UnsupportedVersion(u64),
    InvalidTool(StepId),
    Compile(CompileError),
}

#[derive(Debug)]
pub struct CompiledFixture {
    id: String,
    plan: CompiledWorkflow,
    nodes: Vec<FixtureNode>,
}

impl CompiledFixture {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn plan(&self) -> &CompiledWorkflow {
        &self.plan
    }

    pub fn ordered_fixture_nodes(&self) -> impl ExactSizeIterator<Item = &FixtureNode> {
        self.plan.ordered_indices().map(|index| &self.nodes[index])
    }

    pub fn fixture_nodes(&self) -> &[FixtureNode] {
        &self.nodes
    }
}

type Inputs = Map<String, Value>;

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FixtureNode {
    Tool {
        id: String,
        depends_on: Vec<String>,
        tool: String,
        #[serde(default)]
        inputs: Inputs,
    },
    Agent {
        id: String,
        depends_on: Vec<String>,
        role: String,
        model_profile: String,
        max_turns: NonZeroU8,
        #[serde(default)]
        inputs: Inputs,
    },
    Approval {
        id: String,
        depends_on: Vec<String>,
        #[serde(default)]
        inputs: Inputs,
    },
    Connector {
        id: String,
        depends_on: Vec<String>,
        tool: String,
        #[serde(default)]
        inputs: Inputs,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureDocument {
    schema_version: u64,
    id: String,
    network_mode: FixtureNetworkMode,
    limits: FixtureLimits,
    nodes: Vec<FixtureNode>,
    #[serde(default, rename = "notes")]
    _notes: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum FixtureNetworkMode {
    StrictOffline,
    ConnectorsOnly,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureLimits {
    max_agent_turns: NonZeroU8,
    timeout_seconds: NonZeroU32,
}

impl FixtureNode {
    fn to_step(&self) -> Result<Step, LoadError> {
        let (name, dependencies, kind) = match self {
            Self::Tool {
                id,
                depends_on,
                tool,
                ..
            } => {
                if tool.is_empty() || tool == "email.send" {
                    return Err(LoadError::InvalidTool(step_id(id)?));
                }
                (id, depends_on, StepKind::Tool)
            }
            Self::Agent {
                id,
                depends_on,
                role,
                model_profile,
                max_turns,
                ..
            } => {
                step_id(role)?;
                step_id(model_profile)?;
                (
                    id,
                    depends_on,
                    StepKind::Agent {
                        max_turns: *max_turns,
                    },
                )
            }
            Self::Approval { id, depends_on, .. } => (id, depends_on, StepKind::Approval),
            Self::Connector {
                id,
                depends_on,
                tool,
                ..
            } => {
                if tool != "email.send" {
                    return Err(LoadError::InvalidTool(step_id(id)?));
                }
                (id, depends_on, StepKind::EmailConnector)
            }
        };
        Ok(Step {
            id: step_id(name)?,
            kind,
            dependencies: dependencies
                .iter()
                .map(|id| step_id(id))
                .collect::<Result<_, _>>()?,
        })
    }
}

fn step_id(value: &str) -> Result<StepId, LoadError> {
    StepId::new(value).map_err(LoadError::Compile)
}

pub fn compile_json(bytes: &[u8]) -> Result<CompiledFixture, LoadError> {
    if bytes.len() > MAX_FIXTURE_BYTES {
        return Err(LoadError::TooLarge);
    }
    let document: FixtureDocument = serde_json::from_slice(bytes).map_err(LoadError::Json)?;
    if document.schema_version != 1 {
        return Err(LoadError::UnsupportedVersion(document.schema_version));
    }
    step_id(&document.id)?;
    let plan = WorkflowV1 {
        mode: match document.network_mode {
            FixtureNetworkMode::StrictOffline => NetworkMode::StrictOffline,
            FixtureNetworkMode::ConnectorsOnly => NetworkMode::ConnectorsOnly,
        },
        max_agent_turns: document.limits.max_agent_turns,
        timeout_seconds: document.limits.timeout_seconds,
        steps: document
            .nodes
            .iter()
            .map(FixtureNode::to_step)
            .collect::<Result<_, _>>()?,
    };
    Ok(CompiledFixture {
        id: document.id,
        plan: plan.compile().map_err(LoadError::Compile)?,
        nodes: document.nodes,
    })
}
