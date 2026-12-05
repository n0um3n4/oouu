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
            results: Arc::new(ArtifactStore::open(root)?),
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
            state
                .results
                .publish(&text)
                .map(|artifact| artifact.id)
                .map_err(|_| "Could not save the results. Check the available storage.".to_owned())
        });
    if let Err(error) =
        state
            .library
            .finish_run(id, payload.as_ref().copied().map_err(String::as_str), now())
    {
        eprintln!("Could not finish saving a task result. {error}");
    }
}

pub(crate) fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}
