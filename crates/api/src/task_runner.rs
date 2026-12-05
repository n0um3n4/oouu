use std::error::Error;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use oouu_core::artifact::ArtifactStore;
use oouu_core::journal::imports::ImportCompletion;
use oouu_core::journal::library::{Library, LibraryError};
use oouu_core::journal::task_runs::Work;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::sales_import::SalesImports;

pub(crate) struct TaskRunner {
    stop: watch::Sender<bool>,
    job: JoinHandle<()>,
}

#[derive(Clone)]
pub(crate) struct TaskState {
    pub library: Library,
    pub snapshots: Arc<ArtifactStore>,
    pub results: Arc<ArtifactStore>,
    pub folder: Option<crate::watched_folder::Folder>,
}

impl TaskState {
    pub(crate) fn open(root: &Path) -> io::Result<Self> {
        Ok(Self {
            library: Library::new(&root.join("runs.sqlite3")),
            snapshots: Arc::new(ArtifactStore::open_snapshots(root)?),
            results: Arc::new(ArtifactStore::open_task_results(root)?),
            folder: crate::watched_folder::Folder::configured(),
        })
    }
}

impl TaskRunner {
    pub(crate) fn start(
        state: TaskState,
        imports: Option<Arc<SalesImports>>,
    ) -> Result<Self, LibraryError> {
        state.library.recover_task_runs(now())?;
        state
            .library
            .collect_removed_task_blobs(&state.snapshots, &state.results)?;
        let (stop, mut stopping) = watch::channel(false);
        let job = tokio::spawn(async move {
            let mut next_schedule = Instant::now();
            let mut next_scan = Instant::now();
            loop {
                let check_schedule = Instant::now() >= next_schedule;
                if check_schedule {
                    next_schedule = Instant::now() + Duration::from_secs(15);
                }
                let scan_folder = Instant::now() >= next_scan;
                if scan_folder {
                    next_scan = Instant::now() + Duration::from_secs(60);
                }
                let local = state.clone();
                let imports = imports.clone();
                let runtime = tokio::runtime::Handle::current();
                let processed = tokio::task::spawn_blocking(move || {
                    if check_schedule {
                        for _ in 0..16 {
                            match local.library.admit_scheduled(now()) {
                                Ok(true) => {}
                                Ok(false) => break,
                                Err(error) => {
                                    eprintln!("Could not schedule work. {error}");
                                    break;
                                }
                            }
                        }
                    }
                    if scan_folder
                        && let Some(folder) = &local.folder
                        && let Err(error) = folder.scan(&local, now())
                    {
                        eprintln!("Could not check the watched folder. {error}");
                    }
                    let Some(work) = local.library.claim_run(&local.snapshots, now())? else {
                        return Ok::<_, LibraryError>(false);
                    };
                    execute(&local, work, imports.as_deref(), &runtime);
                    Ok(true)
                })
                .await;
                if *stopping.borrow() {
                    break;
                }
                let wait = match processed {
                    Ok(Ok(true)) => continue,
                    Ok(Ok(false)) => Duration::from_millis(400),
                    Ok(Err(error)) => {
                        eprintln!("Task dispatch paused. {error}");
                        Duration::from_secs(2)
                    }
                    Err(error) => {
                        eprintln!("Task dispatch stopped. {error}");
                        break;
                    }
                };
                tokio::select! {
                    () = tokio::time::sleep(wait) => {}
                    _ = stopping.changed() => break,
                }
            }
        });
        Ok(Self { stop, job })
    }

    pub(crate) async fn shutdown(self) -> Result<(), Box<dyn Error>> {
        let _ = self.stop.send(true);
        self.job.await?;
        Ok(())
    }
}

fn execute(
    state: &TaskState,
    work: Work,
    imports: Option<&SalesImports>,
    runtime: &tokio::runtime::Handle,
) {
    let id = work.id;
    let results = work.admitted.execute(
        |bytes| {
            let imports = imports.ok_or_else(|| {
                io::Error::other("Open oouu with spreadsheet imports to read XLSX.")
            })?;
            match runtime.block_on(imports.summarize_workflow(bytes)) {
                Some(ImportCompletion::Complete(summary)) => Ok(summary),
                Some(ImportCompletion::Rejected) => Err(io::Error::other(
                    "Check the spreadsheet headings and values.",
                )),
                Some(ImportCompletion::LowMemory) => {
                    Err(io::Error::other("Free memory and try the task again."))
                }
                _ => Err(io::Error::other(
                    "The spreadsheet reader is busy or unavailable.",
                )),
            }
        },
        |_, label| state.library.log_step(id, label, now()).unwrap_or(false),
    );
    let payload = results
        .map_err(|error| error.to_string())
        .and_then(|results| {
            let text = serde_json::to_vec(&results)
                .map_err(|_| "Could not prepare the results.".to_owned())?;
            let artifact = state
                .results
                .publish(&text)
                .map(|artifact| artifact.id)
                .map_err(|_| {
                    "Could not save the results. Check the available storage.".to_owned()
                })?;
            Ok((
                artifact,
                results
                    .into_iter()
                    .flat_map(|result| result.dates)
                    .collect::<Vec<_>>(),
            ))
        });
    let (result, dates) = match &payload {
        Ok((artifact, dates)) => (Ok(*artifact), dates.as_slice()),
        Err(error) => (Err(error.as_str()), &[][..]),
    };
    if let Err(error) = state.library.finish_with_dates(id, result, dates, now()) {
        eprintln!("Could not finish saving a task result. {error}");
    }
}

pub(crate) fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use oouu_core::artifact::ArtifactId;
    use oouu_core::journal::RunJournal;
    use oouu_core::journal::library::Definition;
    use oouu_core::journal::queue::RequestKey;
    use oouu_core::journal::task_runs::FileSelection;
    use std::fs::{Permissions, set_permissions};
    use std::os::unix::fs::PermissionsExt;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixListener;
    use tokio::time::timeout;

    #[tokio::test]
    async fn workbook_runs_preserve_the_worker_outcome_and_only_publish_verified_results() {
        let directory = tempfile::tempdir().unwrap();
        set_permissions(directory.path(), Permissions::from_mode(0o700)).unwrap();
        let _journal = RunJournal::open(&directory.path().join("runs.sqlite3")).unwrap();
        let state = TaskState::open(directory.path()).unwrap();
        let task = state
            .library
            .create(
                Definition {
                    title: "Workbook sales".into(),
                    description: "".into(),
                    tags: vec![],
                    source: crate::workflows::SALES.replace(": csv", ": xlsx"),
                },
                false,
            )
            .unwrap();
        let socket = directory.path().join("workbooks.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        set_permissions(&socket, Permissions::from_mode(0o600)).unwrap();
        let imports = Arc::new(SalesImports::open(&socket).unwrap());
        let data = b"synthetic workbook bytes";
        let summary = serde_json::json!({
            "source_sha256": ArtifactId::of(data).to_string(),
            "worksheet": "Sales", "source_rows": [2], "xlsx_contract": "synthetic-sales-xlsx-v1",
            "rows": 1, "currency": "MXN", "total": "0.09",
        });
        let valid = format!("ok\n{summary}");
        for (number, (receipt, expected_error)) in [
            (None, Some("Open oouu with spreadsheet imports")),
            (
                Some("rejected\n"),
                Some("Check the spreadsheet headings and values"),
            ),
            (
                Some("low_memory\n"),
                Some("Free memory and try the task again"),
            ),
            (
                Some("unavailable\n"),
                Some("The spreadsheet reader is busy or unavailable"),
            ),
            (Some(valid.as_str()), None),
        ]
        .into_iter()
        .enumerate()
        {
            let key = RequestKey::parse(&format!("{number:032x}")).unwrap();
            let id = state.library.start_run(task.id, &key, 1).unwrap();
            state
                .library
                .attach_file(
                    FileSelection {
                        run: id,
                        port: "orders",
                        label: "sales.xlsx",
                        bytes: data,
                        remember: false,
                    },
                    &state.snapshots,
                    1,
                )
                .unwrap();
            let work = state
                .library
                .claim_run(&state.snapshots, 2)
                .unwrap()
                .unwrap();
            let runtime = tokio::runtime::Handle::current();
            let worker = receipt.map(|_| Arc::clone(&imports));
            let local = state.clone();
            let run = tokio::task::spawn_blocking(move || {
                execute(&local, work, worker.as_deref(), &runtime);
            });
            if let Some(receipt) = receipt {
                timeout(Duration::from_secs(3), async {
                    let (mut peer, _) = listener.accept().await.unwrap();
                    let mut input = Vec::new();
                    peer.read_to_end(&mut input).await.unwrap();
                    assert_eq!(input, [b"sales.xlsx.v1\n".as_slice(), data].concat());
                    peer.write_all(receipt.as_bytes()).await.unwrap();
                })
                .await
                .unwrap();
            }
            timeout(Duration::from_secs(3), run).await.unwrap().unwrap();
            let details = state.library.details(id, &state.results).unwrap();
            if let Some(message) = expected_error {
                assert_eq!(details.run.state, "failed");
                assert!(details.results.is_empty());
                assert!(details.events.last().unwrap().message.contains(message));
            } else {
                assert_eq!(details.run.state, "finished");
                assert!(details.results[0].text.contains("MXN 0.09"));
            }
        }
    }

    #[tokio::test]
    async fn a_failed_result_commit_recovers_as_interrupted() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("runs.sqlite3");
        let _journal = RunJournal::open(&path).unwrap();
        let state = TaskState::open(directory.path()).unwrap();
        let task = state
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
        let key = RequestKey::parse("b23456789abcdef0123456789abcdef0").unwrap();
        let id = state.library.start_run(task.id, &key, 1).unwrap();
        state
            .library
            .attach_file(
                FileSelection {
                    run: id,
                    port: "orders",
                    label: "sales.csv",
                    bytes: include_bytes!("../../../examples/sales-previous.fixture.csv"),
                    remember: false,
                },
                &state.snapshots,
                1,
            )
            .unwrap();
        let work = state
            .library
            .claim_run(&state.snapshots, 2)
            .unwrap()
            .unwrap();
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection.execute_batch(
            "CREATE TRIGGER abort_result BEFORE UPDATE OF result ON task_runs
             WHEN NEW.result IS NOT NULL BEGIN SELECT RAISE(ABORT, 'synthetic write failure'); END;"
        ).unwrap();
        execute(&state, work, None, &tokio::runtime::Handle::current());
        let unsettled = state.library.details(id, &state.results).unwrap();
        assert_eq!(unsettled.run.state, "running");
        assert!(unsettled.results.is_empty());
        connection
            .execute_batch("DROP TRIGGER abort_result")
            .unwrap();
        state.library.recover_task_runs(now()).unwrap();
        let recovered = state.library.details(id, &state.results).unwrap();
        assert_eq!(recovered.run.state, "interrupted");
        assert!(recovered.results.is_empty());
    }
}
