use std::error::Error;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use oouu_core::artifact::ArtifactStore;
use oouu_core::journal::{JournalError, RunJournal};
use tokio::sync::mpsc::{self, Sender};
use tokio::task::JoinHandle;

pub(crate) struct DemoWorker {
    wake: Sender<()>,
    stopping: Arc<AtomicBool>,
    job: JoinHandle<Result<(), JournalError>>,
}

impl DemoWorker {
    pub(crate) fn start(root: &Path) -> Result<Self, Box<dyn Error>> {
        let artifacts = ArtifactStore::open(root)?;
        let mut journal = RunJournal::open(&root.join("runs.sqlite3"))?;
        journal.recover_interrupted()?;
        let (wake, mut inbox) = mpsc::channel(1);
        let stopping = Arc::new(AtomicBool::new(false));
        let signal = stopping.clone();
        let job = tokio::task::spawn_blocking(move || {
            while !signal.load(Ordering::Acquire) {
                if journal.dispatch_next_demo(&artifacts)?.is_none()
                    && inbox.blocking_recv().is_none()
                {
                    break;
                }
            }
            Ok(())
        });
        Ok(Self {
            wake,
            stopping,
            job,
        })
    }

    pub(crate) fn sender(&self) -> Sender<()> {
        self.wake.clone()
    }

    pub(crate) async fn shutdown(mut self) -> Result<(), Box<dyn Error>> {
        self.request_shutdown();
        (&mut self.job).await??;
        Ok(())
    }

    fn request_shutdown(&self) {
        self.stopping.store(true, Ordering::Release);
        let _ = self.wake.try_send(());
    }
}

impl Drop for DemoWorker {
    fn drop(&mut self) {
        self.request_shutdown();
    }
}
