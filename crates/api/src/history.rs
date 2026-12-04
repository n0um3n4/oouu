use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hyper::{Method, StatusCode};
use oouu_core::artifact::ArtifactStore;
use oouu_core::demos::Demo;
use oouu_core::fixture::REVIEWED_SALES_PREVIEW;
use oouu_core::journal::history::{RunHistory, RunRecord, RunStatus};
use oouu_core::journal::{CancellationRequest, request_cancellation};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use crate::{Reply, json as reply};

#[derive(Clone, Copy)]
pub(crate) struct RunId(i64);

pub(crate) enum RunOperation {
    Recent,
    Preview(RunId),
    DemoReport(RunId),
    Cancel(RunId),
}

impl RunOperation {
    pub(crate) fn parse(method: &Method, path: &str) -> Option<Self> {
        if method == Method::GET && path == "/api/runs" {
            return Some(Self::Recent);
        }
        let (id, suffix) = path.strip_prefix("/api/runs/")?.split_once('/')?;
        if id.starts_with('0') || !id.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let id = RunId(id.parse().ok()?);
        match (method, suffix) {
            (&Method::GET, "preview") => Some(Self::Preview(id)),
            (&Method::GET, "result") => Some(Self::DemoReport(id)),
            (&Method::POST, "cancel") => Some(Self::Cancel(id)),
            _ => None,
        }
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

    pub(crate) async fn execute(self: &Arc<Self>, operation: RunOperation) -> Reply {
        let Ok(permit) = self.jobs.clone().try_acquire_owned() else {
            return unavailable();
        };
        let history = self.clone();
        tokio::task::spawn_blocking(move || {
            // Keep the slot reserved if the HTTP connection times out.
            let _permit = permit;
            history.perform(operation)
        })
        .await
        .unwrap_or_else(|_| unavailable())
    }

    fn perform(&self, operation: RunOperation) -> Reply {
        let open = || RunHistory::open(&self.journal);
        match operation {
            RunOperation::Recent => match open().and_then(|history| history.recent()) {
                Ok(runs) => {
                    let rows: Vec<_> = runs.into_iter().map(run_json).collect();
                    reply(StatusCode::OK, json!({ "runs": rows }).to_string())
                }
                Err(_) => unavailable(),
            },
            RunOperation::Preview(RunId(id)) => match open().and_then(|history| history.get(id)) {
                Ok(Some(run)) => self.preview(run.status, |bytes| bytes == REVIEWED_SALES_PREVIEW),
                Ok(None) => reply(StatusCode::NOT_FOUND, r#"{"error":"run not found"}"#),
                Err(_) => unavailable(),
            },
            RunOperation::DemoReport(RunId(id)) => match open().and_then(|history| history.get(id))
            {
                Ok(Some(run)) if Demo::find(&run.workflow_id).is_some() => {
                    self.preview(run.status, |bytes| is_demo_report(bytes, &run.workflow_id))
                }
                Ok(_) => reply(StatusCode::NOT_FOUND, r#"{"error":"demo run not found"}"#),
                Err(_) => unavailable(),
            },
            RunOperation::Cancel(RunId(id)) => match request_cancellation(&self.journal, id) {
                Ok(CancellationRequest::Accepted) => {
                    reply(StatusCode::ACCEPTED, r#"{"status":"cancelling"}"#)
                }
                Ok(CancellationRequest::NotRunning) => reply(
                    StatusCode::CONFLICT,
                    r#"{"error":"run is no longer active"}"#,
                ),
                Err(_) => unavailable(),
            },
        }
    }

    fn preview(&self, status: RunStatus, validate: impl FnOnce(&[u8]) -> bool) -> Reply {
        let RunStatus::Succeeded(artifact) = status else {
            return reply(
                StatusCode::CONFLICT,
                r#"{"error":"run has no saved preview"}"#,
            );
        };
        match self.artifacts.read(artifact) {
            Ok(bytes) if validate(&bytes) => reply(StatusCode::OK, bytes),
            _ => reply(
                StatusCode::INTERNAL_SERVER_ERROR,
                r#"{"error":"saved preview failed verification"}"#,
            ),
        }
    }
}

fn is_demo_report(bytes: &[u8], template: &str) -> bool {
    serde_json::from_slice::<Value>(bytes).is_ok_and(|report| {
        report["schema_version"] == 1
            && report["template"] == template
            && report["result"].is_object()
    })
}

pub(crate) fn unavailable() -> Reply {
    reply(
        StatusCode::SERVICE_UNAVAILABLE,
        r#"{"error":"run history unavailable"}"#,
    )
}

fn run_json(run: RunRecord) -> Value {
    let status = match run.status {
        RunStatus::Queued => "queued",
        RunStatus::Running => "running",
        RunStatus::Cancelling => "cancelling",
        RunStatus::Cancelled => "cancelled",
        RunStatus::Succeeded(_) => "succeeded",
        RunStatus::Failed => "failed",
        RunStatus::Interrupted => "interrupted",
        RunStatus::DemoRevisionChanged => "demo_revision_changed",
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
        let response = history.execute(RunOperation::Recent).await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }
}
