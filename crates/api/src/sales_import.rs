//! One session-scoped spreadsheet import through the trusted launcher socket.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Limited};
use hyper::body::{Body, Bytes};
use hyper::header::{
    CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, HeaderName, TRANSFER_ENCODING,
};
use hyper::{Method, Request, StatusCode};
use oouu_core::artifact::ArtifactId;
use oouu_core::journal::JournalError;
use oouu_core::journal::imports::{
    ActiveImport, ImportCompletion, ImportIdentity, ImportJournal, ImportReceipt, ImportStatus,
};
use oouu_core::journal::queue::RequestKey;
use oouu_core::sales_summary::{
    MAX_SNAPSHOT_BYTES, MAX_SUMMARY_BYTES, SalesFormat as Format, SalesSummary,
};
use serde_json::json as object;
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore, oneshot};

use crate::{Reply, json, not_found, single_header, single_header_is};

const ROUTE: &str = "/api/sales-import";

pub(crate) enum ImportRequest<'a> {
    Availability,
    Upload(Format),
    Receipt(&'a str),
}

impl<'a> ImportRequest<'a> {
    pub(crate) fn parse(method: &Method, path: &'a str) -> Option<Self> {
        if method == Method::GET && path == ROUTE {
            return Some(Self::Availability);
        }
        match (method, path.strip_prefix(ROUTE)?.strip_prefix('/')?) {
            (&Method::POST, "csv") => Some(Self::Upload(Format::Csv)),
            (&Method::POST, "xlsx") => Some(Self::Upload(Format::Xlsx)),
            (&Method::GET, id) => Some(Self::Receipt(id)),
            _ => None,
        }
    }
}

pub(crate) struct SalesImports {
    socket: PathBuf,
    capacity: Arc<Semaphore>,
    receipts: Mutex<Receipts>,
}

#[derive(Default)]
struct Receipts {
    latest: Option<ImportReceipt>,
    journal: Option<ImportJournal>,
    write_state: ReceiptWriteState,
}

#[derive(Debug, Default, Eq, PartialEq)]
enum ReceiptWriteState {
    #[default]
    Ready,
    StorageExhausted,
    RestartRequired,
}

struct ReceiptWrite {
    ticket: Option<ActiveImport>,
    result: Option<ImportCompletion>,
    permit: OwnedSemaphorePermit,
}

enum Admission {
    Start(Option<ActiveImport>),
    Retry,
    Conflict,
    StorageExhausted,
    Unavailable,
}

impl From<JournalError> for Admission {
    fn from(error: JournalError) -> Self {
        if error.is_storage_exhausted() {
            Self::StorageExhausted
        } else {
            Self::Unavailable
        }
    }
}

impl Receipts {
    fn begin(&mut self, identity: ImportIdentity) -> Admission {
        if self.write_state == ReceiptWriteState::RestartRequired {
            return Admission::Unavailable;
        }
        if let Some(last) = &self.latest {
            if last.status == ImportStatus::Running {
                return Admission::Conflict;
            }
            if last.identity.key == identity.key {
                return if last.identity == identity {
                    Admission::Retry
                } else {
                    Admission::Conflict
                };
            }
        }
        let ticket = self
            .journal
            .as_mut()
            .map(|journal| journal.begin(&identity))
            .transpose();
        let ticket = match ticket {
            Ok(ticket) => ticket,
            Err(error) => return error.into(),
        };
        self.latest = Some(ImportReceipt {
            identity,
            status: ImportStatus::Running,
        });
        Admission::Start(ticket)
    }

    fn finish(
        &mut self,
        ticket: Option<ActiveImport>,
        reply: Option<ImportCompletion>,
    ) -> Option<(ActiveImport, ImportCompletion)> {
        let stored = match (&ticket, &reply) {
            (Some(ticket), Some(result)) => self
                .journal
                .as_mut()
                .expect("a durable ticket owns its journal")
                .finish(ticket, result),
            _ => Ok(()),
        };
        // A lost reply closes admission and leaves the durable receipt for restart recovery.
        self.record_completion(reply.unwrap_or(ImportCompletion::Unavailable), stored)
            .map(|result| (ticket.expect("a deferred commit owns its ticket"), result))
    }

    fn record_completion(
        &mut self,
        result: ImportCompletion,
        stored: Result<(), JournalError>,
    ) -> Option<ImportCompletion> {
        let result = match stored {
            Ok(()) => result,
            Err(error) if error.is_storage_exhausted() => {
                self.write_state = ReceiptWriteState::StorageExhausted;
                return Some(result);
            }
            Err(_) => ImportCompletion::Unavailable,
        };
        self.write_state = match result {
            ImportCompletion::Unavailable => ReceiptWriteState::RestartRequired,
            _ => ReceiptWriteState::Ready,
        };
        self.latest
            .as_mut()
            .expect("an active import owns its receipt")
            .status = ImportStatus::Finished(result);
        None
    }
}

impl SalesImports {
    pub(crate) async fn summarize_workflow(&self, bytes: &[u8]) -> Option<ImportCompletion> {
        let _slot = self.capacity.clone().try_acquire_owned().ok()?;
        transfer(&self.socket, Format::Xlsx, Bytes::copy_from_slice(bytes)).await
    }

    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        #[cfg(unix)]
        {
            use std::fs::symlink_metadata;
            use std::os::unix::fs::{FileTypeExt, PermissionsExt};

            let socket = symlink_metadata(path)?;
            let parent = symlink_metadata(path.parent().unwrap_or_else(|| Path::new("")))?;
            if socket.file_type().is_socket()
                && parent.is_dir()
                && parent.permissions().mode() & 0o077 == 0
                && socket.permissions().mode() & 0o077 == 0
            {
                return Ok(Self {
                    socket: path.to_path_buf(),
                    capacity: Arc::new(Semaphore::new(1)),
                    receipts: Mutex::default(),
                });
            }
        }
        let _ = path;
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "sales imports require a private Unix socket",
        ))
    }

    pub(crate) fn retain(&mut self, journal: ImportJournal) -> Result<(), JournalError> {
        let receipts = self.receipts.get_mut();
        receipts.latest = journal.latest()?;
        receipts.journal = Some(journal);
        Ok(())
    }

    pub(crate) async fn availability(&self) -> Reply {
        let receipts = self.receipts.lock().await;
        let body = match &receipts.latest {
            Some(last) => object!({ "enabled": true, "latest": last.identity.key.as_str() }),
            None => object!({ "enabled": true }),
        };
        json(StatusCode::OK, body.to_string())
    }

    pub(crate) async fn receipt(&self, id: &str) -> Reply {
        let receipts = self.receipts.lock().await;
        let Some(receipt) = receipts
            .latest
            .as_ref()
            .filter(|receipt| receipt.identity.key.as_str() == id)
        else {
            return not_found();
        };
        let body = match &receipt.status {
            ImportStatus::Running
                if receipts.write_state == ReceiptWriteState::StorageExhausted =>
            {
                object!({ "status": "running", "storage_exhausted": true })
            }
            ImportStatus::Running => object!({ "status": "running" }),
            ImportStatus::Interrupted => object!({ "status": "interrupted" }),
            ImportStatus::Finished(ImportCompletion::Complete(summary)) => {
                let draft = summary.prepare_email_draft();
                object!({
                    "status": "complete", "summary": summary, "report": draft.body(), "draft": draft,
                })
            }
            ImportStatus::Finished(ImportCompletion::Rejected) => object!({ "status": "rejected" }),
            ImportStatus::Finished(ImportCompletion::LowMemory) => {
                object!({ "status": "low_memory" })
            }
            ImportStatus::Finished(ImportCompletion::Unavailable)
                if receipts.write_state == ReceiptWriteState::Ready =>
            {
                object!({ "status": "unavailable", "retry_allowed": true })
            }
            ImportStatus::Finished(ImportCompletion::Unavailable) => {
                object!({ "status": "unavailable" })
            }
        };
        json(StatusCode::OK, body.to_string())
    }

    pub(crate) async fn upload<B>(self: &Arc<Self>, format: Format, request: Request<B>) -> Reply
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let headers = request.headers();
        let Some(key) = single_header(headers, HeaderName::from_static("idempotency-key"))
            .and_then(|key| RequestKey::parse(key.to_str().ok()?))
        else {
            return error(StatusCode::BAD_REQUEST, "invalid import request key");
        };
        if !single_header_is(headers, CONTENT_TYPE, "application/octet-stream")
            || headers.contains_key(CONTENT_ENCODING)
            || headers.contains_key(TRANSFER_ENCODING)
        {
            return error(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "expected a raw file upload",
            );
        }
        let Some(length) = single_header(headers, CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok()?.parse::<usize>().ok())
            .filter(|size| *size > 0)
        else {
            return bad_body();
        };
        if length > MAX_SNAPSHOT_BYTES {
            return error(StatusCode::PAYLOAD_TOO_LARGE, "file exceeds 1 MiB");
        }
        let Ok(permit) = self.capacity.clone().try_acquire_owned() else {
            return error(StatusCode::CONFLICT, "another import is running");
        };
        let Ok(collected) = Limited::new(request.into_body(), length).collect().await else {
            return bad_body();
        };
        let raw = collected.to_bytes();
        if raw.len() != length {
            return bad_body();
        }
        let identity = ImportIdentity {
            key,
            format,
            source: ArtifactId::of(&raw),
        };
        let (respond, response) = oneshot::channel();
        // An accepted upload keeps ownership even if the HTTP response is lost.
        tokio::spawn(Arc::clone(self).summarize(identity, raw, respond, permit));
        response.await.unwrap_or_else(|_| unavailable())
    }

    async fn summarize(
        self: Arc<Self>,
        identity: ImportIdentity,
        snapshot: Bytes,
        respond: oneshot::Sender<Reply>,
        permit: OwnedSemaphorePermit,
    ) {
        let format = identity.format;
        let accepted = json(
            StatusCode::ACCEPTED,
            object!({ "id": identity.key.as_str() }).to_string(),
        );
        let imports = Arc::clone(&self);
        let admission =
            tokio::task::spawn_blocking(move || imports.receipts.blocking_lock().begin(identity))
                .await
                .unwrap_or(Admission::Unavailable);
        let reply = match admission {
            Admission::Start(ticket) => {
                let _ = respond.send(accepted);
                let result = transfer(&self.socket, format, snapshot).await;
                let write = ReceiptWrite {
                    ticket,
                    result,
                    permit,
                };
                save_until_settled(write, |write| Arc::clone(&self).save_receipt(write)).await;
                return;
            }
            Admission::Retry => accepted,
            Admission::Conflict => error(
                StatusCode::CONFLICT,
                "import key or active receipt conflicts with this upload",
            ),
            Admission::StorageExhausted => error(
                StatusCode::INSUFFICIENT_STORAGE,
                "Free space where OOUU saves imports, then summarize the file again.",
            ),
            Admission::Unavailable => unavailable(),
        };
        drop(permit);
        let _ = respond.send(reply);
    }

    async fn save_receipt(self: Arc<Self>, write: ReceiptWrite) -> Option<ReceiptWrite> {
        tokio::task::spawn_blocking(move || {
            let ReceiptWrite {
                ticket,
                result,
                permit,
            } = write;
            let mut receipts = self.receipts.blocking_lock();
            match receipts.finish(ticket, result) {
                Some((ticket, result)) => Some(ReceiptWrite {
                    ticket: Some(ticket),
                    result: Some(result),
                    permit,
                }),
                None => {
                    drop(permit);
                    None
                }
            }
        })
        .await
        .ok()
        .flatten()
    }
}

async fn save_until_settled<F>(mut write: ReceiptWrite, mut save: impl FnMut(ReceiptWrite) -> F)
where
    F: Future<Output = Option<ReceiptWrite>>,
{
    while let Some(deferred) = save(write).await {
        tokio::time::sleep(Duration::from_millis(250)).await;
        write = deferred;
    }
}

fn unavailable() -> Reply {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        "import worker or receipt unavailable",
    )
}

fn bad_body() -> Reply {
    error(StatusCode::BAD_REQUEST, "invalid upload length or body")
}

fn error(status: StatusCode, message: &'static str) -> Reply {
    json(status, object!({ "error": message }).to_string())
}

#[cfg(unix)]
async fn transfer(path: &Path, format: Format, data: Bytes) -> Option<ImportCompletion> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixStream;
    use tokio::time::timeout;

    const OK_REPLY: &[u8] = b"ok\n";
    const MAX_REPLY: u64 = (MAX_SUMMARY_BYTES + OK_REPLY.len()) as u64;
    let exchange = async {
        let header: &[u8] = match format {
            Format::Csv => b"sales.csv.v1\n",
            Format::Xlsx => b"sales.xlsx.v1\n",
        };
        let mut stream = UnixStream::connect(path).await?;
        stream.write_all(header).await?;
        stream.write_all(&data).await?;
        stream.shutdown().await?;
        let mut reply = Vec::new();
        stream.take(MAX_REPLY + 1).read_to_end(&mut reply).await?;
        Ok::<_, io::Error>(reply)
    };
    let reply = timeout(Duration::from_secs(420), exchange)
        .await
        .ok()?
        .ok()?;
    match reply.as_slice() {
        b"rejected\n" => Some(ImportCompletion::Rejected),
        b"low_memory\n" => Some(ImportCompletion::LowMemory),
        b"unavailable\n" => Some(ImportCompletion::Unavailable),
        bytes if bytes.starts_with(OK_REPLY) => tokio::task::spawn_blocking(move || {
            SalesSummary::for_snapshot(format, &data, &reply[OK_REPLY.len()..])
                .ok()
                .map(ImportCompletion::Complete)
        })
        .await
        .ok()?,
        _ => None,
    }
}

#[cfg(not(unix))]
async fn transfer(_: &Path, _: Format, _: Bytes) -> Option<ImportCompletion> {
    None
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use http_body_util::Full;
    use serde_json::Value;
    use std::fs::{Permissions, set_permissions};
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixListener;
    use tokio::time::timeout;

    const KEY: &str = "0123456789abcdef0123456789abcdef";

    fn directory() -> tempfile::TempDir {
        tempfile::Builder::new()
            .permissions(Permissions::from_mode(0o700))
            .tempdir()
            .unwrap()
    }

    fn request(key: &str, length: usize, body: &'static [u8]) -> Request<Full<Bytes>> {
        Request::post("/api/sales-import/csv")
            .header(CONTENT_LENGTH, length)
            .header(CONTENT_TYPE, "application/octet-stream")
            .header("idempotency-key", key)
            .body(Full::new(Bytes::from_static(body)))
            .unwrap()
    }

    fn identity(key: &str) -> ImportIdentity {
        ImportIdentity {
            key: RequestKey::parse(key).unwrap(),
            format: Format::Csv,
            source: ArtifactId::of(b"x"),
        }
    }

    #[test]
    fn a_capacity_error_is_a_storage_refusal() {
        let error = JournalError::Io(io::ErrorKind::StorageFull.into());
        assert!(matches!(
            Admission::from(error),
            Admission::StorageExhausted
        ));
    }

    #[tokio::test]
    async fn completed_import_reopens_the_same_unaddressed_draft_from_the_receipt() {
        let temp = directory();
        let socket = temp.path().join("broker.sock");
        let _listener = UnixListener::bind(&socket).unwrap();
        set_permissions(&socket, Permissions::from_mode(0o600)).unwrap();
        let database = temp.path().join("runs.sqlite3");
        let (_, journal) = oouu_core::journal::RunJournal::open_with_imports(&database).unwrap();
        let mut imports = SalesImports::open(&socket).unwrap();
        imports.retain(journal).unwrap();

        let source = b"order_id,currency,amount\norder-1,MXN,0.99\n";
        let digest = ArtifactId::of(source);
        let payload = object!({
            "source_sha256": digest.to_string(), "source_lines": [2], "rows": 1,
            "csv_contract": "synthetic-sales-csv-v1", "currency": "MXN", "total": "0.99",
        });
        let summary =
            SalesSummary::for_snapshot(Format::Csv, source, payload.to_string().as_bytes())
                .unwrap();
        let receipts = imports.receipts.get_mut();
        let Admission::Start(ticket) = receipts.begin(ImportIdentity {
            source: digest,
            ..identity(KEY)
        }) else {
            panic!("expected a retained receipt");
        };
        assert!(
            receipts
                .finish(ticket, Some(ImportCompletion::Complete(summary)))
                .is_none()
        );

        let original = imports
            .receipt(KEY)
            .await
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes();
        let body: Value = serde_json::from_slice(&original).unwrap();
        assert_eq!(body["status"], "complete");
        assert_eq!(
            body["report"].as_str().unwrap().lines().nth(2),
            Some("Total: MXN 0.99")
        );
        assert_eq!(
            body["draft"],
            object!({
                "state": "DRAFT", "subject": "Sales summary", "body": body["report"],
            })
        );

        drop(imports);
        let (_, journal) = oouu_core::journal::RunJournal::open_with_imports(&database).unwrap();
        let mut reopened = SalesImports::open(&socket).unwrap();
        reopened.retain(journal).unwrap();
        assert_eq!(
            reopened
                .receipt(KEY)
                .await
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes(),
            original,
        );
    }

    #[tokio::test]
    async fn storage_delay_keeps_the_receipt_running_until_the_write_succeeds() {
        let temp = directory();
        let path = temp.path().join("broker.sock");
        let _broker = UnixListener::bind(&path).unwrap();
        set_permissions(&path, Permissions::from_mode(0o600)).unwrap();
        let mut imports = SalesImports::open(&path).unwrap();
        let (_, journal) =
            oouu_core::journal::RunJournal::open_with_imports(&temp.path().join("runs.sqlite3"))
                .unwrap();
        imports.retain(journal).unwrap();
        let receipts = imports.receipts.get_mut();
        let Admission::Start(Some(ticket)) = receipts.begin(identity(KEY)) else {
            panic!("expected a retained receipt");
        };
        let write = ReceiptWrite {
            ticket: Some(ticket),
            result: Some(ImportCompletion::Rejected),
            permit: imports.capacity.clone().try_acquire_owned().unwrap(),
        };
        let imports = Arc::new(imports);
        let mut attempts = 0;
        save_until_settled(write, |mut deferred| {
            attempts += 1;
            let attempt = attempts;
            let imports = Arc::clone(&imports);
            async move {
                assert_eq!(
                    imports
                        .upload(Format::Csv, request(&"b".repeat(32), 1, b"x"))
                        .await
                        .status(),
                    StatusCode::CONFLICT
                );
                if attempt > 1 {
                    return imports.save_receipt(deferred).await;
                }
                let failed = Err(JournalError::Io(io::ErrorKind::StorageFull.into()));
                let mut receipts = imports.receipts.lock().await;
                deferred.result =
                    receipts.record_completion(deferred.result.take().unwrap(), failed);
                assert_eq!(
                    receipts.latest.as_ref().unwrap().status,
                    ImportStatus::Running
                );
                drop(receipts);

                let body = imports
                    .receipt(KEY)
                    .await
                    .into_body()
                    .collect()
                    .await
                    .unwrap()
                    .to_bytes();
                assert_eq!(
                    serde_json::from_slice::<Value>(&body).unwrap(),
                    object!({
                        "status": "running", "storage_exhausted": true,
                    })
                );
                Some(deferred)
            }
        })
        .await;
        assert_eq!(attempts, 2);
        assert!(imports.capacity.try_acquire().is_ok());
        let receipts = imports.receipts.lock().await;
        assert_eq!(receipts.write_state, ReceiptWriteState::Ready);
        assert_eq!(
            receipts.latest.as_ref().unwrap().status,
            ImportStatus::Finished(ImportCompletion::Rejected)
        );
    }

    #[tokio::test]
    async fn a_journal_that_refuses_admission_never_receives_a_worker_request() {
        let temp = directory();
        let path = temp.path().join("broker.sock");
        let broker = UnixListener::bind(&path).unwrap();
        set_permissions(&path, Permissions::from_mode(0o600)).unwrap();
        let (_, mut journal) =
            oouu_core::journal::RunJournal::open_with_imports(&temp.path().join("runs.sqlite3"))
                .unwrap();
        let _active = journal.begin(&identity(KEY)).unwrap();
        let mut imports = SalesImports::open(&path).unwrap();
        imports.retain(journal).unwrap();
        // Simulate storage already holding a claim that the service did not observe.
        imports.receipts.get_mut().latest = None;
        let imports = Arc::new(imports);
        let response = imports
            .upload(Format::Csv, request(&"b".repeat(32), 1, b"x"))
            .await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(
            timeout(Duration::from_millis(20), broker.accept())
                .await
                .is_err()
        );
    }

    #[test]
    fn active_receipts_and_failed_terminal_commits_keep_admission_closed() {
        let temp = directory();
        let path = temp.path().join("runs.sqlite3");
        let (_, mut journal) = oouu_core::journal::RunJournal::open_with_imports(&path).unwrap();
        let abandoned = journal.begin(&identity(KEY)).unwrap();
        drop(journal);
        let (_, journal) = oouu_core::journal::RunJournal::open_with_imports(&path).unwrap();
        let mut receipts = Receipts {
            latest: journal.latest().unwrap(),
            journal: Some(journal),
            write_state: ReceiptWriteState::Ready,
        };
        assert!(matches!(
            receipts.begin(identity(&"a".repeat(32))),
            Admission::Start(Some(_))
        ));
        assert!(matches!(
            receipts.begin(identity(&"b".repeat(32))),
            Admission::Conflict
        ));
        assert!(
            receipts
                .finish(Some(abandoned), Some(ImportCompletion::Rejected))
                .is_none()
        );
        assert_eq!(receipts.write_state, ReceiptWriteState::RestartRequired);
        assert_eq!(
            receipts.latest.as_ref().unwrap().status,
            ImportStatus::Finished(ImportCompletion::Unavailable)
        );
        assert_eq!(
            receipts
                .journal
                .as_ref()
                .unwrap()
                .latest()
                .unwrap()
                .unwrap()
                .status,
            ImportStatus::Running
        );
    }

    #[test]
    fn a_lost_worker_reply_leaves_a_retained_import_for_restart_recovery() {
        let temp = directory();
        let path = temp.path().join("runs.sqlite3");
        let (_, journal) = oouu_core::journal::RunJournal::open_with_imports(&path).unwrap();
        let mut receipts = Receipts {
            journal: Some(journal),
            ..Default::default()
        };
        let Admission::Start(ticket) = receipts.begin(identity(KEY)) else {
            panic!("import was not saved")
        };
        assert!(receipts.finish(ticket, None).is_none());
        assert_eq!(receipts.write_state, ReceiptWriteState::RestartRequired);
        assert_eq!(
            receipts
                .journal
                .as_ref()
                .unwrap()
                .latest()
                .unwrap()
                .unwrap()
                .status,
            ImportStatus::Running
        );
        drop(receipts);
        let (_, journal) = oouu_core::journal::RunJournal::open_with_imports(&path).unwrap();
        assert_eq!(
            journal.latest().unwrap().unwrap().status,
            ImportStatus::Interrupted
        );
    }

    #[test]
    fn rejects_regular_files_links_and_accessible_worker_sockets() {
        let temp = directory();
        let root = temp.path();
        let path = root.join("broker.sock");
        let link = root.join("other.sock");
        std::fs::write(&path, "regular file").unwrap();
        assert!(SalesImports::open(&path).is_err());
        std::fs::remove_file(&path).unwrap();
        let _listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        set_permissions(&path, Permissions::from_mode(0o660)).unwrap();
        assert!(SalesImports::open(&path).is_err());
        set_permissions(&path, Permissions::from_mode(0o600)).unwrap();
        set_permissions(root, Permissions::from_mode(0o755)).unwrap();
        assert!(SalesImports::open(&path).is_err());
        set_permissions(root, Permissions::from_mode(0o700)).unwrap();
        symlink(&path, &link).unwrap();
        assert!(SalesImports::open(&link).is_err());
        let alias = root.join("alias");
        symlink(root, &alias).unwrap();
        assert!(SalesImports::open(&alias.join("broker.sock")).is_err());
        assert!(SalesImports::open(&path).is_ok());
    }

    #[tokio::test]
    async fn refuses_encoding_and_frames_that_disagree_with_the_length() {
        let temp = directory();
        let path = temp.path().join("broker.sock");
        let listener = UnixListener::bind(&path).unwrap();
        set_permissions(&path, Permissions::from_mode(0o600)).unwrap();
        let imports = Arc::new(SalesImports::open(&path).unwrap());
        for header in [CONTENT_ENCODING, TRANSFER_ENCODING] {
            let mut upload = request(KEY, 1, b"x");
            upload
                .headers_mut()
                .insert(header, "unknown".parse().unwrap());
            assert_eq!(
                imports.upload(Format::Csv, upload).await.status(),
                StatusCode::UNSUPPORTED_MEDIA_TYPE
            );
        }
        for (length, body) in [(1, b"two".as_slice()), (2, b"x"), (0, b"")] {
            let received = imports
                .upload(Format::Csv, request(KEY, length, body))
                .await;
            assert_eq!(received.status(), StatusCode::BAD_REQUEST);
        }
        assert_eq!(imports.receipt(KEY).await.status(), StatusCode::NOT_FOUND);
        assert!(
            timeout(Duration::from_millis(20), listener.accept())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn admits_after_rejection_and_low_memory_but_stops_when_the_broker_is_lost() {
        let temp = directory();
        let path = temp.path().join("broker.sock");
        let listener = UnixListener::bind(&path).unwrap();
        set_permissions(&path, Permissions::from_mode(0o600)).unwrap();
        let imports = Arc::new(SalesImports::open(&path).unwrap());
        let finish = |key, final_status| {
            let imports = imports.clone();
            async move {
                timeout(Duration::from_secs(2), async {
                    loop {
                        let reply = imports
                            .receipt(key)
                            .await
                            .into_body()
                            .collect()
                            .await
                            .unwrap()
                            .to_bytes();
                        let result: Value = serde_json::from_slice(&reply).unwrap();
                        if result["status"] == final_status {
                            break;
                        }
                        assert_eq!(result["status"], "running");
                        tokio::task::yield_now().await;
                    }
                })
                .await
                .unwrap();
            }
        };
        assert_eq!(
            imports
                .upload(Format::Xlsx, request(KEY, 1, b"x"))
                .await
                .status(),
            StatusCode::ACCEPTED
        );
        let (mut peer, _) = timeout(Duration::from_secs(2), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let mut received = Vec::new();
        timeout(Duration::from_secs(2), peer.read_to_end(&mut received))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(received, b"sales.xlsx.v1\nx");
        peer.write_all(b"rejected\n").await.unwrap();
        drop(peer);
        finish(KEY, "rejected").await;
        assert_eq!(
            imports
                .upload(Format::Csv, request(KEY, 1, b"x"))
                .await
                .status(),
            StatusCode::CONFLICT
        );
        let next = "123456789abcdef0123456789abcdef0";
        assert_eq!(
            imports
                .upload(Format::Csv, request(next, 1, b"x"))
                .await
                .status(),
            StatusCode::ACCEPTED
        );
        let (mut peer, _) = timeout(Duration::from_secs(2), listener.accept())
            .await
            .unwrap()
            .unwrap();
        timeout(Duration::from_secs(2), peer.read_to_end(&mut Vec::new()))
            .await
            .unwrap()
            .unwrap();
        peer.write_all(b"low_memory\n").await.unwrap();
        drop(peer);
        finish(next, "low_memory").await;

        drop(listener);
        let last = "f".repeat(32);
        assert_eq!(
            imports
                .upload(Format::Csv, request(&last, 1, b"x"))
                .await
                .status(),
            StatusCode::ACCEPTED
        );
        finish(&last, "unavailable").await;
        assert_eq!(imports.receipt(KEY).await.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            imports
                .upload(Format::Csv, request(KEY, 1, b"x"))
                .await
                .status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[tokio::test]
    async fn refuses_oversized_malformed_and_unbound_responses() {
        let temp = directory();
        let path = temp.path().join("broker.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let data = Bytes::from_static(b"order_id,currency,amount\norder-1,MXN,0.99\n");
        let digest = ArtifactId::of(&data);
        let mut summary = object!({"source_sha256": digest.to_string(), "source_lines": [2],
            "csv_contract": "synthetic-sales-csv-v1", "rows": 1, "currency": "MXN", "total": "1.001"});
        let malformed = format!("ok\n{summary}").into_bytes();
        summary["total"] = "1.00".into();
        let incorrect_total = format!("ok\n{summary}").into_bytes();
        summary["total"] = "0.99".into();
        let valid =
            SalesSummary::for_snapshot(Format::Csv, &data, summary.to_string().as_bytes()).unwrap();
        let mut oversized = b"ok\n".to_vec();
        oversized.resize(MAX_SUMMARY_BYTES + 4, b' ');
        for (response, expected) in [
            (oversized, None),
            (
                b"unavailable\n".to_vec(),
                Some(ImportCompletion::Unavailable),
            ),
            (b"ok\n{".to_vec(), None),
            (b"low_memory\nunexpected".to_vec(), None),
            (b"ok\n{\"source_sha256\":\"wrong\"}".to_vec(), None),
            (malformed, None),
            (incorrect_total, None),
            (
                format!("ok\n{summary}").into_bytes(),
                Some(ImportCompletion::Complete(valid)),
            ),
            (Vec::new(), None),
        ] {
            let server = async {
                let (mut peer, _) = listener.accept().await.unwrap();
                peer.read_to_end(&mut Vec::new()).await.unwrap();
                peer.write_all(&response).await.unwrap();
            };
            let (outcome, ()) = timeout(Duration::from_secs(2), async {
                tokio::join!(transfer(&path, Format::Csv, data.clone()), server)
            })
            .await
            .unwrap();
            assert_eq!(outcome, expected);
        }
    }
}
