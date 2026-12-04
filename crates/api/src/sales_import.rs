//! One session-scoped spreadsheet import through the trusted launcher socket.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use http_body_util::{BodyExt, Limited};
use hyper::body::{Body, Bytes};
use hyper::header::{
    CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, HeaderName, TRANSFER_ENCODING,
};
use hyper::{Method, Request, StatusCode};
use oouu_core::artifact::ArtifactId;
use oouu_core::journal::queue::RequestKey;
use serde_json::{Value, json as object};
use tokio::sync::Semaphore;

use crate::{Reply, json, not_found, single_header, single_header_is};

const ROUTE: &str = "/api/sales-import";
const MAX_SNAPSHOT: usize = 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Csv,
    Xlsx,
}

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

enum Outcome {
    Running,
    Complete(Value),
    Rejected,
    Unavailable,
}

struct Receipt {
    key: RequestKey,
    format: Format,
    digest: ArtifactId,
    outcome: Outcome,
}

pub(crate) struct SalesImports {
    socket: PathBuf,
    capacity: Arc<Semaphore>,
    latest: Mutex<Option<Receipt>>,
}

impl SalesImports {
    pub(crate) fn open(path: &Path) -> io::Result<Arc<Self>> {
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
                return Ok(Arc::new(Self {
                    socket: path.to_path_buf(),
                    capacity: Arc::new(Semaphore::new(1)),
                    latest: Mutex::new(None),
                }));
            }
        }
        let _ = path;
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "sales imports require a private Unix socket",
        ))
    }

    pub(crate) fn receipt(&self, id: &str) -> Reply {
        let latest = self.latest.lock().expect("sales import state");
        let Some(receipt) = latest.as_ref().filter(|receipt| receipt.key.as_str() == id) else {
            return not_found();
        };
        let body = match &receipt.outcome {
            Outcome::Running => object!({ "status": "running" }),
            Outcome::Complete(report) => object!({ "status": "complete", "summary": report }),
            Outcome::Rejected => object!({ "status": "rejected" }),
            Outcome::Unavailable => object!({ "status": "unavailable" }),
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
        if length > MAX_SNAPSHOT {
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
        let digest = ArtifactId::of(&raw);
        let accepted = json(
            StatusCode::ACCEPTED,
            object!({ "id": key.as_str() }).to_string(),
        );
        let mut latest = self.latest.lock().expect("sales import state");
        if let Some(last) = latest.as_ref() {
            if matches!(last.outcome, Outcome::Unavailable) {
                return error(StatusCode::SERVICE_UNAVAILABLE, "import worker unavailable");
            }
            if last.key.as_str() == key.as_str() {
                return if last.digest == digest && last.format == format {
                    accepted
                } else {
                    error(
                        StatusCode::CONFLICT,
                        "import key belongs to a different snapshot",
                    )
                };
            }
        }
        *latest = Some(Receipt {
            key,
            digest,
            format,
            outcome: Outcome::Running,
        });
        let imports = self.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let result = transfer(&imports.socket, format, raw, digest).await;
            imports
                .latest
                .lock()
                .expect("sales import state")
                .as_mut()
                .expect("an active import owns its receipt")
                .outcome = result;
        });
        accepted
    }
}

fn bad_body() -> Reply {
    error(StatusCode::BAD_REQUEST, "invalid upload length or body")
}

fn error(status: StatusCode, message: &'static str) -> Reply {
    json(status, object!({ "error": message }).to_string())
}

#[cfg(unix)]
async fn transfer(path: &Path, format: Format, data: Bytes, digest: ArtifactId) -> Outcome {
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixStream;
    use tokio::time::timeout;

    const MAX_REPLY: u64 = 64 * 1024 + 3;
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
    let Ok(Ok(reply)) = timeout(Duration::from_secs(420), exchange).await else {
        return Outcome::Unavailable;
    };
    if reply == b"rejected\n" {
        return Outcome::Rejected;
    }
    if reply.len() as u64 <= MAX_REPLY
        && let Some(body) = reply.strip_prefix(b"ok\n")
        && let Ok(summary) = serde_json::from_slice::<Value>(body)
        && summary["source_sha256"].as_str() == Some(digest.to_string().as_str())
    {
        return Outcome::Complete(summary);
    }
    Outcome::Unavailable
}

#[cfg(not(unix))]
async fn transfer(_: &Path, _: Format, _: Bytes, _: ArtifactId) -> Outcome {
    Outcome::Unavailable
}
