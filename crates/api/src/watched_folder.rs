use std::io;
use std::path::PathBuf;
use std::time::Duration;

use hyper::body::{Body, Bytes};
use hyper::{Method, Request};
use oouu_core::artifact::ArtifactId;
use oouu_core::journal::library::LibraryError;
use oouu_core::journal::task_watch::WatchJob;
use oouu_core::sales_summary::MAX_SNAPSHOT_BYTES;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Reply;
use crate::library::local;
use crate::task_runner::TaskState;
use crate::workflows::read_json;

#[derive(Clone)]
pub(crate) struct Folder {
    path: PathBuf,
}

#[derive(Debug, Deserialize)]
struct Identity {
    identity: String,
}

#[derive(Debug, Deserialize)]
struct Candidate {
    name: String,
    digest: String,
}

#[derive(Deserialize)]
struct Candidates {
    files: Vec<Candidate>,
}

impl Folder {
    pub(crate) fn configured() -> Option<Self> {
        std::env::var_os("OOUU_FOLDER_SOCKET").map(|path| Self { path: path.into() })
    }

    #[cfg(unix)]
    fn exchange(&self, request: Value, limit: usize) -> io::Result<Vec<u8>> {
        use std::{
            io::{Read, Write},
            net::Shutdown,
            os::unix::net::UnixStream,
        };
        let mut stream = UnixStream::connect(&self.path)?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        stream.set_write_timeout(Some(Duration::from_secs(3)))?;
        stream.write_all(request.to_string().as_bytes())?;
        stream.shutdown(Shutdown::Write)?;
        let mut data = Vec::new();
        stream.take((limit + 1) as u64).read_to_end(&mut data)?;
        if data.len() > limit {
            return Err(io::Error::other(
                "The watched folder response was too large.",
            ));
        }
        Ok(data)
    }

    #[cfg(not(unix))]
    fn exchange(&self, _: Value, _: usize) -> io::Result<Vec<u8>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Choose a packaged Linux preview.",
        ))
    }

    fn identity(&self) -> io::Result<String> {
        Ok(
            serde_json::from_slice::<Identity>(&self.exchange(json!({"action":"identity"}), 512)?)?
                .identity,
        )
    }

    pub(crate) fn scan(&self, tasks: &TaskState, now: i64) -> Result<(), LibraryError> {
        for job in tasks.library.waiting_watches()? {
            if let Err(error) = self.scan_one(tasks, &job, now) {
                tasks
                    .library
                    .log_folder_wait(&job, &error.to_string(), now)?;
            }
        }
        Ok(())
    }

    fn scan_one(&self, tasks: &TaskState, job: &WatchJob, now: i64) -> Result<(), LibraryError> {
        let input = self.exchange(json!({
            "action":"list", "identity":job.grant.identity, "prefix":job.prefix, "suffix":job.suffix,
        }), 16 * 1024).map_err(|_| folder_unavailable())?;
        let candidates: Candidates =
            serde_json::from_slice(&input).map_err(|_| folder_unavailable())?;
        let mut fresh = Vec::new();
        for candidate in candidates.files {
            if !tasks
                .library
                .seen_watched_file(job, &candidate.name, &candidate.digest)?
            {
                fresh.push(candidate);
            }
        }
        match fresh.as_slice() {
            [] => Ok(()),
            [file] => {
                let data = self.exchange(json!({
                    "action":"read", "identity":job.grant.identity, "prefix":job.prefix, "suffix":job.suffix,
                    "name":file.name, "digest":file.digest,
                }), MAX_SNAPSHOT_BYTES + 3).map_err(|_| folder_unavailable())?;
                let bytes = data.strip_prefix(b"ok\n").ok_or_else(folder_unavailable)?;
                if ArtifactId::of(bytes).to_string() != file.digest {
                    return Err(folder_unavailable());
                }
                tasks.library.attach_watched_file(job, &file.name, bytes, &tasks.snapshots, now)
            }
            _ => tasks.library.log_folder_wait(job,
                "Several matching files are ready. Choose one from your watched folder to continue.", now),
        }
    }
}

fn folder_unavailable() -> LibraryError {
    LibraryError::Invalid("Could not use the watched folder. Check that it is connected.".into())
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Change {
    Connect,
    Disconnect,
    Watch {
        task: i64,
        revision: i64,
        port: String,
        prefix: String,
    },
}

pub(crate) enum FolderRequest {
    Read,
    Changes,
    Rules(i64),
}

impl FolderRequest {
    pub(crate) fn parse(method: &Method, path: &str) -> Option<Self> {
        match (method, path) {
            (&Method::GET, "/api/folder") => Some(Self::Read),
            (&Method::POST, "/api/folder") => Some(Self::Changes),
            (&Method::GET, _) => path
                .strip_prefix("/api/tasks/")?
                .strip_suffix("/watch")?
                .parse()
                .ok()
                .filter(|task| *task > 0)
                .map(Self::Rules),
            _ => None,
        }
    }

    pub(crate) async fn reply<B>(self, state: TaskState, request: Request<B>) -> Reply
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        match self {
            Self::Read => local(move || Ok(json!({"available":state.folder.is_some(), "connected":state.library.folder_grant()?.is_some()}))).await,
            Self::Rules(task) => local(move || Ok(json!({"rules":state.library.watched_rules(task)?}))).await,
            Self::Changes => {
                let change: Change = match read_json(request).await {
                    Ok(change) => change,
                    Err(reply) => return *reply,
                };
                local(move || {
                    match change {
                        Change::Connect => {
                            let folder = state.folder.ok_or_else(folder_unavailable)?;
                            let identity = folder.identity().map_err(|_| folder_unavailable())?;
                            state.library.connect_folder(&identity)?;
                        }
                        Change::Disconnect => state.library.disconnect_folder()?,
                        Change::Watch { task, revision, port, prefix } =>
                            state.library.configure_watch(task, revision, &port, &prefix)?,
                    }
                    Ok(json!({"saved":true}))
                }).await
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use oouu_core::journal::RunJournal;
    use oouu_core::journal::library::Definition;
    use oouu_core::schedule::{Repeat, ScheduleRule};
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;

    #[test]
    fn reads_the_qualified_local_snapshot_for_a_due_occurrence() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("runs.sqlite3");
        let _owner = RunJournal::open(&path).unwrap();
        let local = TaskState::open(root.path()).unwrap();
        let folder = Folder {
            path: root.path().join("folder.sock"),
        };
        let listener = UnixListener::bind(&folder.path).unwrap();
        listener.set_nonblocking(true).unwrap();
        const CSV: &[u8] = include_bytes!("../../../examples/sales-previous.fixture.csv");
        let worker = std::thread::spawn(move || {
            for number in 0..7 {
                let deadline = std::time::Instant::now() + Duration::from_secs(3);
                let (mut client, _) = loop {
                    match listener.accept() {
                        Ok(peer) => break peer,
                        Err(error)
                            if error.kind() == io::ErrorKind::WouldBlock
                                && std::time::Instant::now() < deadline =>
                        {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        Err(error) => {
                            panic!("No folder test request for exchange {number}. {error}")
                        }
                    }
                };
                client
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut input = Vec::new();
                client.read_to_end(&mut input).unwrap();
                let request: Value = serde_json::from_slice(&input).unwrap();
                let data = match request["action"].as_str().unwrap() {
                    "identity" if number == 0 => vec![b'x'; 513],
                    "identity" => br#"{"identity":"12:34"}"#.to_vec(),
                    "list" => {
                        assert_eq!(request["prefix"], "sales-");
                        if number == 5 {
                            let pretend = ArtifactId::of(b"different").to_string();
                            let response =
                                json!({"files": [{"name": "sales-week.csv", "digest": pretend}]});
                            client.write_all(response.to_string().as_bytes()).unwrap();
                            continue;
                        }
                        json!({"files":[{"name":"sales-week.csv","digest":ArtifactId::of(CSV).to_string()}]}).to_string().into_bytes()
                    }
                    "read" => {
                        assert_eq!(request["name"], "sales-week.csv");
                        [b"ok\n".as_slice(), CSV].concat()
                    }
                    _ => unreachable!(),
                };
                client.write_all(&data).unwrap();
            }
        });
        assert!(
            folder
                .identity()
                .unwrap_err()
                .to_string()
                .contains("too large")
        );
        local
            .library
            .connect_folder(&folder.identity().unwrap())
            .unwrap();
        let task = local
            .library
            .create(
                Definition {
                    title: "Weekly sales".into(),
                    description: "".into(),
                    tags: vec![],
                    source: crate::workflows::SALES.into(),
                },
                false,
            )
            .unwrap();
        let rule = ScheduleRule {
            repeat: Repeat::Daily,
            time: "08:00".into(),
            zone: "UTC".into(),
        };
        local
            .library
            .configure_watch(task.id, task.revision, "orders", "sales-")
            .unwrap();
        let due = local
            .library
            .set_task_schedule(task.id, task.revision, &rule, 0)
            .unwrap()[0];
        assert!(local.library.admit_scheduled(due).unwrap());
        let job = local.library.waiting_watches().unwrap().pop().unwrap();
        Folder {
            path: root.path().join("offline.sock"),
        }
        .scan(&local, due)
        .unwrap();
        let before = local.library.details(job.run, &local.results).unwrap();
        assert!(
            before
                .events
                .last()
                .unwrap()
                .message
                .contains("Check that it is connected.")
        );
        folder.scan(&local, due).unwrap();
        folder.scan_one(&local, &job, due).unwrap();
        assert!(folder.scan_one(&local, &job, due).is_err());
        assert!(
            local
                .library
                .claim_run(&local.snapshots, due)
                .unwrap()
                .is_some()
        );
        worker.join().unwrap();
    }
}
