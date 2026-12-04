use std::error::Error;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use oouu_core::artifact::ArtifactStore;
use oouu_core::journal::queue::{DemoDispatch, DemoDispatcher};
use oouu_core::journal::{JournalError, RunJournal};
use tokio::sync::mpsc::{self, Receiver, Sender};
use tokio::task::JoinHandle;

#[derive(Clone)]
pub(crate) struct DemoQueueHandle {
    wake: Sender<()>,
    storage_exhausted: Arc<AtomicBool>,
}

impl DemoQueueHandle {
    pub(crate) fn channel() -> (Self, Receiver<()>) {
        let (wake, inbox) = mpsc::channel(1);
        let handle = Self {
            wake,
            storage_exhausted: Arc::new(AtomicBool::new(false)),
        };
        (handle, inbox)
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.wake.is_closed()
    }

    pub(crate) fn storage_exhausted(&self) -> bool {
        self.storage_exhausted.load(Ordering::Acquire)
    }

    pub(crate) fn notify(&self) {
        let _ = self.wake.try_send(());
    }
}

pub(crate) struct DemoWorker {
    queue: DemoQueueHandle,
    stopping: Arc<AtomicBool>,
    job: JoinHandle<Result<(), JournalError>>,
}

impl DemoWorker {
    pub(crate) fn start(root: &Path, journal: RunJournal) -> Result<Self, Box<dyn Error>> {
        let artifacts = ArtifactStore::open(root)?;
        let mut dispatcher = DemoDispatcher::new(journal)?;
        let (queue, mut inbox) = DemoQueueHandle::channel();
        let storage = queue.storage_exhausted.clone();
        let stopping = Arc::new(AtomicBool::new(false));
        let signal = stopping.clone();
        let job = tokio::task::spawn_blocking(move || {
            while !signal.load(Ordering::Acquire) {
                let outcome = dispatcher.dispatch(&artifacts)?;
                storage.store(outcome == DemoDispatch::StorageExhausted, Ordering::Release);
                match outcome {
                    DemoDispatch::Idle => {
                        if inbox.blocking_recv().is_none() {
                            break;
                        }
                    }
                    DemoDispatch::Settled(_) => {}
                    DemoDispatch::StorageExhausted => {
                        std::thread::sleep(Duration::from_millis(250))
                    }
                }
            }
            Ok(())
        });
        Ok(Self {
            queue,
            stopping,
            job,
        })
    }

    pub(crate) fn queue(&self) -> DemoQueueHandle {
        self.queue.clone()
    }

    pub(crate) async fn shutdown(mut self) -> Result<(), Box<dyn Error>> {
        self.request_shutdown();
        (&mut self.job).await??;
        Ok(())
    }

    fn request_shutdown(&self) {
        self.stopping.store(true, Ordering::Release);
        self.queue.notify();
    }
}

impl Drop for DemoWorker {
    fn drop(&mut self) {
        self.request_shutdown();
    }
}
