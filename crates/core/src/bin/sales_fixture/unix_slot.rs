//! Exchange one frame on a caller-owned, single-use socket.

use std::fs;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

pub(super) fn exchange(path: &Path, request: &[u8], deadline: Instant) -> io::Result<Vec<u8>> {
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
        let stream = accept_one(listener, deadline)?;
        stream.set_nonblocking(false)?;
        let mut slot = SlotConnection { stream, deadline };
        slot.write_request(request)?;
        let preview = super::read_preview(slot)?;
        time_remaining(deadline)?;
        Ok(preview)
    })();
    fs::remove_file(path)?;
    result
}

fn accept_one(listener: UnixListener, deadline: Instant) -> io::Result<UnixStream> {
    listener.set_nonblocking(true)?;
    loop {
        let remaining = time_remaining(deadline)?;
        match listener.accept() {
            Ok((stream, _)) => return Ok(stream),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(remaining.min(super::POLL_INTERVAL));
            }
            Err(error) => return Err(error),
        }
    }
}

struct SlotConnection {
    stream: UnixStream,
    deadline: Instant,
}

impl SlotConnection {
    fn write_request(&mut self, mut request: &[u8]) -> io::Result<()> {
        while !request.is_empty() {
            self.stream
                .set_write_timeout(Some(time_remaining(self.deadline)?))?;
            let written = self.stream.write(request)?;
            if written == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            request = &request[written..];
        }
        self.stream.shutdown(Shutdown::Write)
    }
}

impl Read for SlotConnection {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream
            .set_read_timeout(Some(time_remaining(self.deadline)?))?;
        self.stream.read(buffer)
    }
}

fn time_remaining(deadline: Instant) -> io::Result<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "sales worker slot deadline expired",
        ));
    }
    Ok(remaining)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_shared_directories_and_keeps_existing_paths() {
        let directory = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let path = directory.path().join("worker.sock");
        fs::write(&path, b"ordinary file").unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        assert!(exchange(&path, b"", deadline).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"ordinary file");
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o750)).unwrap();
        let error = exchange(&path, b"", deadline).unwrap_err();
        assert!(error.to_string().contains("private slot directory"));
    }

    #[test]
    fn an_unclaimed_slot_times_out_and_removes_its_socket() {
        let directory = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let path = directory.path().join("job.sock");
        let deadline = Instant::now() + Duration::from_millis(50);
        assert_eq!(
            exchange(&path, b"", deadline).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        assert!(!path.exists());
    }

    #[test]
    fn response_requires_eof_before_the_deadline() {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        peer.write_all(b"partial response").unwrap();
        let slot = SlotConnection {
            stream,
            deadline: Instant::now() + Duration::from_millis(50),
        };
        let error = super::super::read_preview(slot).unwrap_err();
        assert!(matches!(
            error.kind(),
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
        ));
        assert_eq!(
            time_remaining(Instant::now()).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
    }
}
