use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hyper::StatusCode;
use oouu_core::artifact::ArtifactStore;
use oouu_core::fixture::REVIEWED_SALES_PREVIEW;
use oouu_core::journal::history::{RunHistory, RunRecord, RunStatus};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use crate::{Reply, json as reply};

#[derive(Clone, Copy)]
pub(crate) struct RunId(i64);

pub(crate) enum Query {
    Recent,
    Preview(RunId),
}

impl Query {
    pub(crate) fn parse(path: &str) -> Option<Self> {
        if path == "/api/runs" {
            return Some(Self::Recent);
        }
        let id = path.strip_prefix("/api/runs/")?.strip_suffix("/preview")?;
        if id.starts_with('0') || !id.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        Some(Self::Preview(RunId(id.parse().ok()?)))
    }
}

pub(crate) struct History {
    journal: PathBuf,
    artifacts: ArtifactStore,
    jobs: Arc<Semaphore>,
}

impl History {
    pub(crate) fn open(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        Ok(Self {
            journal: root.join("runs.sqlite3"),
            artifacts: ArtifactStore::open(&root)?,
            jobs: Arc::new(Semaphore::new(2)),
        })
    }

    pub(crate) async fn execute(self: &Arc<Self>, query: Query) -> Reply {
        let Ok(permit) = self.jobs.clone().try_acquire_owned() else {
            return unavailable();
        };
        let history = self.clone();
        tokio::task::spawn_blocking(move || {
            // Keep the slot reserved if the HTTP connection times out.
            let _permit = permit;
            history.read(query)
        })
        .await
        .unwrap_or_else(|_| unavailable())
    }

    fn read(&self, query: Query) -> Reply {
        let Ok(history) = RunHistory::open(&self.journal) else {
            return unavailable();
        };
        match query {
            Query::Recent => match history.recent() {
                Ok(runs) => {
                    let rows: Vec<_> = runs.into_iter().map(run_json).collect();
                    reply(StatusCode::OK, json!({ "runs": rows }).to_string())
                }
                Err(_) => unavailable(),
            },
            Query::Preview(RunId(id)) => match history.get(id) {
                Ok(Some(run)) => self.preview(run.status),
                Ok(None) => reply(StatusCode::NOT_FOUND, r#"{"error":"run not found"}"#),
                Err(_) => unavailable(),
            },
        }
    }

    fn preview(&self, status: RunStatus) -> Reply {
        let RunStatus::Succeeded(artifact) = status else {
            return reply(
                StatusCode::CONFLICT,
                r#"{"error":"run has no saved preview"}"#,
            );
        };
        match self.artifacts.read(artifact) {
            Ok(bytes) if bytes == REVIEWED_SALES_PREVIEW => reply(StatusCode::OK, bytes),
            _ => reply(
                StatusCode::INTERNAL_SERVER_ERROR,
                r#"{"error":"saved preview failed verification"}"#,
            ),
        }
    }
}

pub(crate) fn unavailable() -> Reply {
    reply(
        StatusCode::SERVICE_UNAVAILABLE,
        r#"{"error":"run history unavailable"}"#,
    )
}

fn run_json(run: RunRecord) -> Value {
    let status = match run.status {
        RunStatus::Running => "running",
        RunStatus::Cancelling => "cancelling",
        RunStatus::Cancelled => "cancelled",
        RunStatus::Succeeded(_) => "succeeded",
        RunStatus::Failed => "failed",
        RunStatus::Interrupted => "interrupted",
    };
    json!({ "id": run.id.to_string(), "workflow_id": run.workflow_id, "status": status })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn returns_unavailable_when_both_blocking_slots_are_reserved() {
        let root = tempfile::tempdir().unwrap();
        let history = Arc::new(History::open(root.path()).unwrap());
        let _occupied = history.jobs.try_acquire_many(2).unwrap();
        let response = history.execute(Query::Recent).await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }
}
