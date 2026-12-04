//! Bounded I/O for the sales fixture worker transports.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const MAX_PREVIEW_BYTES: usize = 64 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(10);

#[derive(Clone, Copy)]
pub(super) struct WorkerBudget<'run> {
    deadline: Instant,
    checkpoint: &'run dyn Fn() -> io::Result<()>,
}

impl<'run> WorkerBudget<'run> {
    pub(super) fn new(deadline: Instant, checkpoint: &'run dyn Fn() -> io::Result<()>) -> Self {
        Self {
            deadline,
            checkpoint,
        }
    }

    fn remaining(self) -> io::Result<Duration> {
        (self.checkpoint)()?;
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "sales fixture deadline expired",
            ));
        }
        Ok(remaining)
    }

    fn poll_delay(self) -> io::Result<Duration> {
        Ok(self.remaining()?.min(POLL_INTERVAL))
    }
}

#[cfg(unix)]
#[path = "unix_slot.rs"]
mod unix_slot;

pub(super) enum Transport {
    Python(PathBuf),
    #[cfg(unix)]
    UnixSlot(PathBuf),
}

impl Transport {
    pub(super) fn exchange(&self, request: &[u8], budget: WorkerBudget<'_>) -> io::Result<Vec<u8>> {
        budget.remaining()?;
        match self {
            Self::Python(path) => {
                let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/demo.py");
                let mut command = Command::new(path);
                command
                    .args(["-I", "-B"])
                    .arg(script)
                    .arg("--worker")
                    .env_clear();
                capture(command, request, budget)
            }
            #[cfg(unix)]
            Self::UnixSlot(path) => unix_slot::exchange(path, request, budget),
        }
    }
}

fn capture(mut command: Command, input: &[u8], budget: WorkerBudget<'_>) -> io::Result<Vec<u8>> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().expect("stdin was piped");
    let stdout = child.stdout.take().expect("stdout was piped");

    thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(input));
        let reader = scope.spawn(move || read_preview(stdout));

        // Reap the child before joining pipe threads on every failure path.
        let status = match wait_until(&mut child, budget) {
            Ok(status) => status,
            Err(error) => {
                let _ = child.kill();
                child.wait()?;
                return Err(error);
            }
        };
        let output = reader
            .join()
            .map_err(|_| io::Error::other("sales worker output reader stopped"))??;
        if !status.success() {
            return Err(io::Error::other(format!(
                "sales fixture tool exited with {status}"
            )));
        }
        writer
            .join()
            .map_err(|_| io::Error::other("sales worker input writer stopped"))??;
        Ok(output)
    })
}

fn read_preview(reader: impl Read) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    reader
        .take(MAX_PREVIEW_BYTES as u64 + 1)
        .read_to_end(&mut output)?;
    if output.len() > MAX_PREVIEW_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "sales fixture preview exceeds 64 KiB",
        ));
    }
    Ok(output)
}

fn wait_until(child: &mut Child, budget: WorkerBudget<'_>) -> io::Result<ExitStatus> {
    loop {
        let delay = budget.poll_delay()?;
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        thread::sleep(delay);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn python(code: &str) -> Command {
        let mut command = Command::new("/usr/bin/python3");
        command.args(["-I", "-B", "-c", code]).env_clear();
        command
    }

    #[test]
    fn returns_only_a_complete_response_within_the_byte_limit() {
        let echo = python("import sys; sys.stdout.buffer.write(sys.stdin.buffer.read())");
        let budget = WorkerBudget::new(Instant::now() + Duration::from_secs(5), &|| Ok(()));
        assert_eq!(capture(echo, b"fixture", budget).unwrap(), b"fixture");
        for size in [MAX_PREVIEW_BYTES, MAX_PREVIEW_BYTES + 1] {
            let command = python(&format!(
                "import sys; sys.stdout.buffer.write(b'x' * {size})"
            ));
            let result = capture(command, b"", budget);
            if size == MAX_PREVIEW_BYTES {
                assert_eq!(result.unwrap().len(), size);
            } else {
                assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
            }
        }
    }

    #[test]
    fn deadline_terminates_and_reaps_a_stalled_child() {
        let start = Instant::now();
        let stall = python("import time; time.sleep(10)");
        let budget = WorkerBudget::new(start + Duration::from_millis(100), &|| Ok(()));
        let error = capture(stall, b"fixture", budget).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn cancellation_terminates_and_reaps_a_stalled_child() {
        let checks = Cell::new(0);
        let checkpoint = || {
            if checks.replace(checks.get() + 1) >= 2 {
                return Err(io::Error::other("operator cancelled"));
            }
            Ok(())
        };
        let start = Instant::now();
        let budget = WorkerBudget::new(start + Duration::from_secs(5), &checkpoint);
        let stall = python("import time; time.sleep(10)");
        assert_eq!(
            capture(stall, b"", budget).unwrap_err().to_string(),
            "operator cancelled"
        );
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
