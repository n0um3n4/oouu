use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hyper::{Method, StatusCode};
use oouu_core::artifact::ArtifactStore;
use oouu_core::demos::{CATALOG, Demo};
use oouu_core::fixture::REVIEWED_SALES_PREVIEW;
use oouu_core::journal::history::{RunHistory, RunRecord, RunStatus};
use oouu_core::journal::queue::{DemoRequest, Enqueue, RequestKey};
use oouu_core::journal::{CancellationRequest, JournalError, request_cancellation};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use crate::demo_worker::DemoQueueHandle;
use crate::{Reply, json as reply};

#[derive(Clone, Copy)]
pub(crate) struct RunId(i64);

pub(crate) enum RunOperation {
    Catalog,
    EnqueueDemo(DemoRequest, Option<RequestKey>),
    Recent,
    Preview(RunId),
    DemoReport(RunId),
    Cancel(RunId),
}

impl RunOperation {
    pub(crate) fn parse(method: &Method, path: &str, key: Option<&str>) -> Option<Self> {
        if method == Method::GET && path == "/api/demos" {
            return Some(Self::Catalog);
        }
        if method == Method::POST
            && let Some(id) = path
                .strip_prefix("/api/demos/")
                .and_then(|path| path.strip_suffix("/run"))
        {
            return Some(Self::EnqueueDemo(
                DemoRequest::Start(Demo::find(id)?),
                key.and_then(RequestKey::parse),
            ));
        }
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
            (&Method::POST, "retry") => Some(Self::EnqueueDemo(
                DemoRequest::Retry(id.0),
                key.and_then(RequestKey::parse),
            )),
            _ => None,
        }
    }
}

pub(crate) struct History {
    journal: PathBuf,
    artifacts: ArtifactStore,
    jobs: Arc<Semaphore>,
    queue: Option<DemoQueueHandle>,
}

impl History {
    pub(crate) fn open(root: &Path, queue: Option<DemoQueueHandle>) -> io::Result<Self> {
        let root = root.canonicalize()?;
        Ok(Self {
            journal: root.join("runs.sqlite3"),
            artifacts: ArtifactStore::open(&root)?,
            jobs: Arc::new(Semaphore::new(2)),
            queue,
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
            RunOperation::Catalog => self.catalog(),
            RunOperation::EnqueueDemo(request, key) => self.enqueue_demo(request, key),
            RunOperation::Recent => match open().and_then(|history| history.recent()) {
                Ok(runs) => {
                    let dispatcher = self.dispatcher();
                    let rows: Vec<_> = runs
                        .into_iter()
                        .map(|run| run_json(run, dispatcher.is_some()))
                        .collect();
                    reply(StatusCode::OK, json!({
                        "runs": rows,
                        "storage_exhausted": dispatcher.is_some_and(DemoQueueHandle::storage_exhausted),
                    }).to_string())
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
                Err(error) => write_failed(error),
            },
        }
    }

    fn catalog(&self) -> Reply {
        let demos = match &self.queue {
            None => Vec::new(),
            Some(queue) if queue.is_closed() => return unavailable(),
            Some(_) => CATALOG
                .iter()
                .map(|demo| json!({"id": demo.id, "title": demo.title}))
                .collect(),
        };
        reply(StatusCode::OK, json!({"demos": demos}).to_string())
    }

    fn dispatcher(&self) -> Option<&DemoQueueHandle> {
        self.queue.as_ref().filter(|queue| !queue.is_closed())
    }

    fn enqueue_demo(&self, request: DemoRequest, key: Option<RequestKey>) -> Reply {
        let Some(queue) = self.dispatcher() else {
            return reply(
                StatusCode::SERVICE_UNAVAILABLE,
                r#"{"error":"demo dispatcher unavailable"}"#,
            );
        };
        let Some(key) = key else {
            return reply(
                StatusCode::BAD_REQUEST,
                r#"{"error":"invalid idempotency key"}"#,
            );
        };
        match request.enqueue(&self.journal, &key) {
            Ok(Enqueue::Accepted(id)) => {
                queue.notify();
                reply(
                    StatusCode::ACCEPTED,
                    json!({"id": id.to_string()}).to_string(),
                )
            }
            Ok(Enqueue::Conflict) => reply(
                StatusCode::CONFLICT,
                r#"{"error":"request key belongs to another workflow request"}"#,
            ),
            Ok(Enqueue::Full) => reply(
                StatusCode::TOO_MANY_REQUESTS,
                r#"{"error":"demo queue is full"}"#,
            ),
            Ok(Enqueue::RetryUnavailable) => reply(
                StatusCode::CONFLICT,
                r#"{"error":"this run cannot be retried"}"#,
            ),
            Err(error) => write_failed(error),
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

fn write_failed(error: JournalError) -> Reply {
    if error.is_storage_exhausted() {
        reply(
            StatusCode::INSUFFICIENT_STORAGE,
            r#"{"error":"Free space on the drive where OOUU saves runs, then try again."}"#,
        )
    } else {
        unavailable()
    }
}

fn run_json(run: RunRecord, retry_enabled: bool) -> Value {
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
    let report = if Demo::find(&run.workflow_id).is_some() {
        "demo"
    } else {
        "sales"
    };
    json!({
        "id": run.id.to_string(),
        "workflow_id": run.workflow_id,
        "status": status,
        "report": report,
        "retryable": retry_enabled && run.retryable,
        "retry_of": run.retry_of.map(|id| id.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn returns_unavailable_when_both_blocking_slots_are_reserved() {
        let root = tempfile::tempdir().unwrap();
        let history = Arc::new(History::open(root.path(), None).unwrap());
        let _occupied = history.jobs.try_acquire_many(2).unwrap();
        let response = history.execute(RunOperation::Recent).await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[test]
    fn closed_dispatcher_and_full_queues_have_distinct_responses() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("runs.sqlite3");
        drop(oouu_core::journal::RunJournal::open(&path).unwrap());
        let (queue, inbox) = DemoQueueHandle::channel();
        let history = History::open(root.path(), Some(queue)).unwrap();
        let demo = Demo::find("repair-quotes").unwrap();
        for n in 1..=17 {
            let key = RequestKey::parse(&format!("{n:032x}")).unwrap();
            let expected = if n <= 16 {
                StatusCode::ACCEPTED
            } else {
                StatusCode::TOO_MANY_REQUESTS
            };
            assert_eq!(
                history
                    .enqueue_demo(DemoRequest::Start(demo), Some(key))
                    .status(),
                expected,
            );
        }
        drop(inbox);
        assert_eq!(history.catalog().status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            history
                .enqueue_demo(DemoRequest::Start(demo), None)
                .status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[test]
    fn saved_demo_report_requires_the_supported_schema_and_result_shape() {
        assert!(!is_demo_report(b"garbled", "repair-quotes"));
        assert!(!is_demo_report(
            br#"{"schema_version":2,"template":"repair-quotes","result":{}}"#,
            "repair-quotes"
        ));
        assert!(!is_demo_report(
            br#"{"schema_version":1,"template":"repair-quotes","result":[]}"#,
            "repair-quotes"
        ));
    }

    #[test]
    fn only_storage_capacity_errors_request_more_space() {
        for kind in [io::ErrorKind::StorageFull, io::ErrorKind::QuotaExceeded] {
            let error = JournalError::from(io::Error::from(kind));
            assert_eq!(
                write_failed(error).status(),
                StatusCode::INSUFFICIENT_STORAGE
            );
        }
        for error in [
            JournalError::WriterActive,
            io::Error::from(io::ErrorKind::PermissionDenied).into(),
        ] {
            assert_eq!(
                write_failed(error).status(),
                StatusCode::SERVICE_UNAVAILABLE
            );
        }
    }
}
