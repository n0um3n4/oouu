//! Supervise one user-authorized catalog transfer per preview service.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hyper::{Method, StatusCode};
use oouu_core::model_candidate::{CpuCandidate, ModelCandidate};
use serde::{Deserialize, Serialize};
use tokio::process::{Child, Command};
use tokio::sync::oneshot;
use tokio::time::timeout;

use crate::{Reply, json, not_found};

const DOWNLOAD_DEADLINE: Duration = Duration::from_secs(30 * 60);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DownloadTools {
    source: PathBuf,
    python: PathBuf,
    setpriv: PathBuf,
    cache_identity: String,
}

pub(crate) struct ModelDownloads {
    directory: PathBuf,
    source: DownloadSource,
    catalog: [ModelCandidate; 2],
    state: Arc<Mutex<Transfers>>,
}

enum DownloadSource {
    Process(DownloadTools),
    #[cfg(unix)]
    Packaged(crate::model_broker::ModelBroker),
}

enum Transfer {
    Process(Child),
    #[cfg(unix)]
    Packaged(crate::model_broker::ModelBroker, CpuCandidate),
}

#[derive(Default)]
struct Transfers {
    active: Option<Active>,
    outcome: [Option<Status>; 2],
}

struct Active {
    index: usize,
    pause: Option<oneshot::Sender<()>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Ready,
    Saved,
    Downloading,
    Pausing,
    Paused,
    Verified,
    TransferFailed,
    IntegrityFailed,
    StorageFull,
    Busy,
    Unavailable,
}

impl Status {
    // Exit status contract of scripts.download_model.DownloadExit.
    fn from_exit(code: Option<i32>) -> Self {
        match code {
            Some(0) => Self::Verified,
            Some(10) => Self::TransferFailed,
            Some(11) => Self::IntegrityFailed,
            Some(12) => Self::StorageFull,
            Some(13) => Self::Busy,
            _ => Self::Unavailable,
        }
    }
}

#[derive(Serialize)]
struct Snapshot {
    status: Status,
    received_bytes: u64,
    size_bytes: u64,
}

impl ModelDownloads {
    pub(crate) fn new(
        directory: PathBuf,
        tools: DownloadTools,
        catalog: [ModelCandidate; 2],
    ) -> Self {
        Self {
            directory,
            source: DownloadSource::Process(tools),
            catalog,
            state: Arc::default(),
        }
    }

    #[cfg(unix)]
    pub(crate) fn packaged(
        directory: PathBuf,
        broker: crate::model_broker::ModelBroker,
        catalog: [ModelCandidate; 2],
    ) -> Self {
        Self {
            directory,
            source: DownloadSource::Packaged(broker),
            catalog,
            state: Arc::default(),
        }
    }

    pub(crate) fn reply(&self, method: &Method, path: &str) -> Reply {
        let id = path.strip_suffix("/pause").unwrap_or(path);
        let Some(index) = self
            .catalog
            .iter()
            .position(|candidate| candidate.id() == id)
        else {
            return not_found();
        };
        let code = match (method, path == id) {
            (&Method::GET, true) => StatusCode::OK,
            (&Method::POST, true) => self.start(index),
            (&Method::POST, false) => self.pause(index),
            _ => return not_found(),
        };
        json(
            code,
            serde_json::to_vec(&self.snapshot(index)).expect("serialize model download status"),
        )
    }

    fn start(&self, index: usize) -> StatusCode {
        let mut state = self.state.lock().unwrap();
        if state.active.is_some() {
            return StatusCode::CONFLICT;
        }
        let kind = [CpuCandidate::Small, CpuCandidate::Reference][index];
        let Ok(job) = self.source.launch(&self.directory, kind) else {
            state.outcome[index] = Some(Status::Unavailable);
            return StatusCode::SERVICE_UNAVAILABLE;
        };
        let (send, receive) = oneshot::channel();
        state.active = Some(Active {
            index,
            pause: Some(send),
        });
        let shared = Arc::clone(&self.state);
        tokio::spawn(async move {
            let outcome = job.run(receive, DOWNLOAD_DEADLINE).await;
            let mut state = shared.lock().unwrap();
            state.outcome[index] = Some(outcome);
            state.active = None;
        });
        StatusCode::ACCEPTED
    }

    fn pause(&self, index: usize) -> StatusCode {
        let mut state = self.state.lock().unwrap();
        match state.active.as_mut().filter(|active| active.index == index) {
            Some(active) => {
                if let Some(send) = active.pause.take() {
                    let _ = send.send(());
                }
                StatusCode::ACCEPTED
            }
            None => StatusCode::CONFLICT,
        }
    }

    fn snapshot(&self, index: usize) -> Snapshot {
        let state = self.state.lock().unwrap();
        let candidate = &self.catalog[index];
        let size_bytes = candidate.size_bytes();
        let (saved, received_bytes) = cached_model(&self.directory, candidate);
        let active = state.active.as_ref().filter(|active| active.index == index);
        let status = match active {
            Some(active) if active.pause.is_some() => Status::Downloading,
            Some(_) => Status::Pausing,
            None => state.outcome[index]
                .filter(|status| *status != Status::Verified || saved)
                .unwrap_or(if saved { Status::Saved } else { Status::Ready }),
        };
        Snapshot {
            status,
            received_bytes,
            size_bytes,
        }
    }
}

impl DownloadSource {
    fn launch(&self, directory: &Path, kind: CpuCandidate) -> std::io::Result<Transfer> {
        let tools = match self {
            Self::Process(tools) => tools,
            #[cfg(unix)]
            Self::Packaged(broker) => return Ok(Transfer::Packaged(broker.clone(), kind)),
        };
        Command::new(&tools.setpriv)
            .args(["--pdeathsig", "KILL", "--"])
            .arg(&tools.python)
            .args([
                "-B",
                "-E",
                "-S",
                "-m",
                "scripts.download_model",
                kind.cli_name(),
            ])
            .arg(kind.manifest_digest().to_string())
            .arg(directory)
            .arg(&tools.cache_identity)
            .arg(std::process::id().to_string())
            .current_dir(&tools.source)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map(Transfer::Process)
    }
}

impl Transfer {
    async fn run(self, pause: oneshot::Receiver<()>, deadline: Duration) -> Status {
        match self {
            Self::Process(child) => supervise(child, pause, deadline).await,
            #[cfg(unix)]
            Self::Packaged(broker, kind) => tokio::select! {
                biased;
                result = timeout(deadline, broker.download(kind)) => match result {
                    Ok(Ok(exit)) => Status::from_exit(Some(exit)),
                    Ok(Err(_)) => Status::Unavailable,
                    Err(_) => Status::TransferFailed,
                },
                _ = pause => Status::Paused,
            },
        }
    }
}

pub(crate) fn cached_model(directory: &Path, candidate: &ModelCandidate) -> (bool, u64) {
    let name = candidate.artifact_name();
    let size = candidate.size_bytes();
    if file_size(&directory.join(&name)) == size {
        return (true, size);
    }
    let partial = file_size(&directory.join(format!("{name}.part")));
    (false, if partial <= size { partial } else { 0 })
}

fn file_size(path: &Path) -> u64 {
    match fs::symlink_metadata(path) {
        Ok(info) if info.is_file() => info.len(),
        _ => 0,
    }
}

async fn supervise(mut child: Child, pause: oneshot::Receiver<()>, deadline: Duration) -> Status {
    let status = tokio::select! {
        biased;
        result = timeout(deadline, child.wait()) => match result {
            Ok(Ok(exit)) => Status::from_exit(exit.code()),
            Ok(Err(_)) => Status::Unavailable,
            Err(_) => Status::TransferFailed,
        },
        _ = pause => Status::Paused,
    };
    let _ = child.kill().await;
    status
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use oouu_core::model_candidate::evaluation_candidates;
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test]
    async fn packaged_jobs_report_failures_and_release_the_socket_on_pause() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::UnixListener;

        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let path = root.path().join("models.sock");
        let listener = UnixListener::bind(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let broker = crate::model_broker::ModelBroker(path);
        let kind = CpuCandidate::Small;
        let candidate = format!("{} {}\n", kind.cli_name(), kind.manifest_digest());
        for (reply, expected) in [
            (Some("10\n"), Status::TransferFailed),
            (Some("bad\n"), Status::Unavailable),
            (None, Status::Paused),
        ] {
            let (pause, signal) = oneshot::channel();
            let active = tokio::spawn(
                Transfer::Packaged(broker.clone(), kind).run(signal, Duration::from_secs(3)),
            );
            let (mut stream, _) = timeout(Duration::from_secs(2), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut request = vec![0; candidate.len()];
            stream.read_exact(&mut request).await.unwrap();
            assert_eq!(request, candidate.as_bytes());
            if let Some(reply) = reply {
                stream.write_all(reply.as_bytes()).await.unwrap();
                drop(stream);
            } else {
                pause.send(()).unwrap();
                assert_eq!(
                    stream.read_u8().await.unwrap_err().kind(),
                    std::io::ErrorKind::UnexpectedEof
                );
            }
            assert_eq!(active.await.unwrap(), expected);
        }
        let (_pause, signal) = oneshot::channel();
        assert_eq!(
            Transfer::Packaged(broker, kind)
                .run(signal, Duration::from_millis(10))
                .await,
            Status::TransferFailed
        );
    }

    #[tokio::test]
    async fn admits_one_pinned_download_and_releases_it_after_pause() {
        let directory = tempfile::tempdir().unwrap();
        let worker = directory.path().join("fixture-downloader");
        fs::write(&worker, "#!/bin/sh\nexec sleep 30\n").unwrap();
        fs::set_permissions(&worker, fs::Permissions::from_mode(0o700)).unwrap();
        let downloads = ModelDownloads::new(
            directory.path().into(),
            DownloadTools {
                source: directory.path().into(),
                python: PathBuf::new(),
                setpriv: worker.clone(),
                cache_identity: String::new(),
            },
            evaluation_candidates().unwrap(),
        );
        let candidate = &downloads.catalog[0];
        let id = candidate.id();
        let file = directory.path().join(candidate.artifact_name());
        fs::write(file.with_extension("gguf.part"), b"part").unwrap();
        assert_eq!(downloads.snapshot(0).received_bytes, 4);
        fs::File::create(file.with_extension("gguf.part"))
            .unwrap()
            .set_len(candidate.size_bytes() + 1)
            .unwrap();
        assert_eq!(downloads.snapshot(0).received_bytes, 0);
        assert_eq!(downloads.reply(&Method::GET, id).status(), StatusCode::OK);
        assert_eq!(
            downloads
                .reply(&Method::GET, &format!("{id}/pause"))
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            downloads.reply(&Method::POST, "unknown").status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            downloads.reply(&Method::POST, id).status(),
            StatusCode::ACCEPTED
        );
        assert_eq!(downloads.snapshot(0).status, Status::Downloading);
        assert_eq!(downloads.start(1), StatusCode::CONFLICT);
        assert_eq!(downloads.pause(1), StatusCode::CONFLICT);
        assert_eq!(downloads.pause(0), StatusCode::ACCEPTED);
        assert_eq!(downloads.pause(0), StatusCode::ACCEPTED);
        assert_eq!(downloads.snapshot(0).status, Status::Pausing);
        timeout(Duration::from_secs(2), async {
            while downloads.snapshot(0).status != Status::Paused {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        downloads.state.lock().unwrap().outcome[0] = Some(Status::Verified);
        assert_eq!(downloads.snapshot(0).status, Status::Ready);
        fs::File::create(file)
            .unwrap()
            .set_len(candidate.size_bytes())
            .unwrap();
        assert_eq!(downloads.snapshot(1).status, Status::Ready);
        assert_eq!(downloads.snapshot(0).status, Status::Verified);
        assert_eq!(downloads.snapshot(0).received_bytes, candidate.size_bytes());
        fs::remove_file(worker).unwrap();
        assert_eq!(downloads.start(0), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn bounds_transfer_time_and_interprets_worker_results() {
        for (command, duration, expected) in [
            ("exit 11", Duration::from_secs(2), Status::IntegrityFailed),
            (
                "exec sleep 30",
                Duration::from_millis(10),
                Status::TransferFailed,
            ),
        ] {
            let child = Command::new("/bin/sh")
                .args(["-c", command])
                .kill_on_drop(true)
                .spawn()
                .unwrap();
            let (_send, receive) = oneshot::channel();
            assert_eq!(supervise(child, receive, duration).await, expected);
        }
    }
}
