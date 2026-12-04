//! Exchange one frame on a caller-owned, single-use socket.

use std::fs;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::thread;

use super::WorkerBudget;

pub(super) fn exchange(
    path: &Path,
    request: &[u8],
    budget: WorkerBudget<'_>,
) -> io::Result<Vec<u8>> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "missing worker slot directory")
    })?;
    let directory = fs::symlink_metadata(parent)?;
    if !directory.is_dir() || directory.permissions().mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "worker socket requires a private slot directory",
        ));
    }
    let listener = UnixListener::bind(path)?;
    let result = (|| {
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let (stream, _) = wait_for_io(budget, || listener.accept())?;
        drop(listener);
        stream.set_nonblocking(true)?;
        let mut slot = SlotConnection { stream, budget };
        slot.write_request(request)?;
        let preview = super::read_preview(slot)?;
        budget.remaining()?;
        Ok(preview)
    })();
    fs::remove_file(path)?;
    result
}

fn wait_for_io<T>(
    budget: WorkerBudget<'_>,
    mut operation: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    loop {
        let delay = budget.poll_delay()?;
        match operation() {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(delay);
            }
            result => return result,
        }
    }
}

struct SlotConnection<'run> {
    stream: UnixStream,
    budget: WorkerBudget<'run>,
}

impl SlotConnection<'_> {
    fn write_request(&mut self, mut request: &[u8]) -> io::Result<()> {
        while !request.is_empty() {
            let written = wait_for_io(self.budget, || self.stream.write(request))?;
            if written == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            request = &request[written..];
        }
        self.stream.shutdown(Shutdown::Write)
    }
}

impl Read for SlotConnection<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        wait_for_io(self.budget, || self.stream.read(buffer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    #[test]
    fn refuses_shared_directories_and_keeps_existing_paths() {
        let directory = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let path = directory.path().join("worker.sock");
        fs::write(&path, b"ordinary file").unwrap();
        let budget = WorkerBudget::new(Instant::now() + Duration::from_secs(10), &|| Ok(()));
        assert!(exchange(&path, b"", budget).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"ordinary file");
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o750)).unwrap();
        let error = exchange(&path, b"", budget).unwrap_err();
        assert!(error.to_string().contains("private slot directory"));
    }

    #[test]
    fn an_unclaimed_slot_times_out_and_removes_its_socket() {
        let directory = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let path = directory.path().join("job.sock");
        let budget = WorkerBudget::new(Instant::now() + Duration::from_millis(50), &|| Ok(()));
        assert_eq!(
            exchange(&path, b"", budget).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        assert!(!path.exists());
    }

    #[test]
    fn response_requires_eof_before_the_deadline() {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        peer.write_all(b"partial response").unwrap();
        stream.set_nonblocking(true).unwrap();
        let budget = WorkerBudget::new(Instant::now() + Duration::from_millis(50), &|| Ok(()));
        let error = super::super::read_preview(SlotConnection { stream, budget }).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn cancellation_interrupts_an_incomplete_socket_response() {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        peer.write_all(b"partial response").unwrap();
        stream.set_nonblocking(true).unwrap();
        let checks = Cell::new(0);
        let checkpoint = || {
            if checks.replace(checks.get() + 1) >= 2 {
                return Err(io::Error::other("operator cancelled"));
            }
            Ok(())
        };
        let budget = WorkerBudget::new(Instant::now() + Duration::from_secs(5), &checkpoint);
        assert_eq!(
            super::super::read_preview(SlotConnection { stream, budget })
                .unwrap_err()
                .to_string(),
            "operator cancelled"
        );
    }
}
