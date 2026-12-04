use std::path::{Path, PathBuf};
use std::process::Command;

use rusqlite::Connection;

use serde_json::Value;

const DRIVER: &str = env!("CARGO_BIN_EXE_sales_fixture");

#[cfg(unix)]
struct RunningFixture(std::process::Child);

#[cfg(unix)]
impl Drop for RunningFixture {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(unix)]
fn connect_to_fixture_slot(endpoint: &Path) -> std::os::unix::net::UnixStream {
    use std::io::ErrorKind;
    use std::os::unix::net::UnixStream;
    use std::thread;
    use std::time::{Duration, Instant};

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match UnixStream::connect(endpoint) {
            Ok(peer) => return peer,
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused
                ) && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("test worker slot connection failed: {error}"),
        }
    }
}

fn preview_blobs(directory: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "blob")
        })
        .collect()
}

#[test]
fn publishes_the_reviewed_preview_through_the_real_worker() {
    let expected: Value =
        serde_json::from_slice(include_bytes!("../../../quality/demo-result.json")).unwrap();
    let first = Command::new(DRIVER)
        .arg("/usr/bin/python3")
        .output()
        .unwrap();
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let actual: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(actual, expected);
    let second = Command::new(DRIVER)
        .arg("/usr/bin/python3")
        .output()
        .unwrap();
    assert!(second.status.success());
    assert_eq!(first.stdout, second.stdout);
}

#[test]
fn summarizes_only_supported_csv_snapshots_through_the_real_worker() {
    use std::io::Write;
    use std::process::Stdio;

    use oouu_core::artifact::ArtifactId;

    let run = |source: &[u8]| {
        let mut driver = Command::new(DRIVER)
            .args(["summarize-csv", "/usr/bin/python3"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        driver.stdin.take().unwrap().write_all(source).unwrap();
        driver.wait_with_output().unwrap()
    };
    let source = b"order_id,currency,amount\r\n\"one\",MXN,0.10\r\ntwo,MXN,-0.01\r\n";
    let result = run(source);
    assert!(result.status.success(), "{:?}", result);
    let summary: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        summary,
        serde_json::json!({
            "source_sha256": ArtifactId::of(source).to_string(),
            "source_lines": [2, 3], "rows": 2, "currency": "MXN", "total": "0.09",
            "csv_contract": "synthetic-sales-csv-v1",
        })
    );
    for rejected in [
        b"order_id,currency,amount\na,USD,1.00\n".as_slice(),
        b"order_id,currency,amount\na,MXN,1.001\n",
        b"order_id,currency,amount\na,MXN,1.00\na,MXN,2.00\n",
    ] {
        let result = run(rejected);
        assert!(!result.status.success(), "{:?}", result);
        assert!(result.stdout.is_empty());
    }

    let mut large = String::from("order_id,currency,amount\n");
    for row in 1..=1_001 {
        use std::fmt::Write as _;
        writeln!(large, "order-{row},MXN,1").unwrap();
    }
    let result = run(large.as_bytes());
    assert!(!result.status.success(), "{:?}", result);
    assert!(result.stdout.is_empty());
}

#[test]
fn summarizes_an_explicit_xlsx_snapshot_through_the_real_worker() {
    use std::io::Write;
    use std::process::Stdio;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let generated = Command::new("/usr/bin/python3")
        .args([
            "-B",
            "-c",
            concat!(
                "import sys\n",
                "from scripts.sales_xlsx_fixture import archive_parts, fixture_parts\n",
                "sys.stdout.buffer.write(archive_parts(fixture_parts().items()))\n",
            ),
        ])
        .current_dir(root)
        .env_clear()
        .output()
        .unwrap();
    assert!(generated.status.success(), "{:?}", generated);
    let mut driver = Command::new(DRIVER)
        .args(["summarize-xlsx", "/usr/bin/python3"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    driver
        .stdin
        .take()
        .unwrap()
        .write_all(&generated.stdout)
        .unwrap();
    let result = driver.wait_with_output().unwrap();
    assert!(result.status.success(), "{:?}", result);
    let summary: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        summary["source_sha256"],
        oouu_core::artifact::ArtifactId::of(&generated.stdout).to_string()
    );
    assert_eq!(summary["source_rows"], serde_json::json!([2, 3]));
    assert_eq!(summary["total"], "0.09");
}

#[cfg(unix)]
#[test]
fn summarizes_through_a_relative_socket_in_a_long_private_path() {
    use std::fs::DirBuilder;
    use std::io::Write;
    use std::os::unix::fs::DirBuilderExt;
    use std::process::Stdio;

    let directory = tempfile::tempdir().unwrap();
    let slot = directory.path().join("nested-state-".repeat(10));
    DirBuilder::new().mode(0o700).create(&slot).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/demo.py")
        .canonicalize()
        .unwrap();
    let mut worker = RunningFixture(
        Command::new("/usr/bin/python3")
            .args(["-I", "-B"])
            .arg(script)
            .args(["--socket", "job.sock"])
            .current_dir(&slot)
            .spawn()
            .unwrap(),
    );
    let mut verifier = Command::new(DRIVER)
        .args(["summarize-csv", "isolated", "job.sock"])
        .current_dir(&slot)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    verifier
        .stdin
        .take()
        .unwrap()
        .write_all(include_bytes!(
            "../../../examples/sales-previous.fixture.csv"
        ))
        .unwrap();
    let result = verifier.wait_with_output().unwrap();
    assert!(result.status.success(), "{:?}", result);
    let summary: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(summary["total"], "3.50");
    assert!(worker.0.wait().unwrap().success());
    assert!(!slot.join("job.sock").exists());
}

#[test]
fn missing_arguments_and_worker_failures_do_not_publish() {
    let invalid = Command::new(DRIVER).output().unwrap();
    assert!(!invalid.status.success());
    assert!(invalid.stdout.is_empty());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("usage"));

    let failed = Command::new(DRIVER).arg("/usr/bin/false").output().unwrap();
    assert!(!failed.status.success());
    assert!(failed.stdout.is_empty());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("summarize"));
}

#[cfg(unix)]
#[test]
fn refuses_occupied_slots_and_unverified_worker_responses() {
    use std::fs;
    use std::io::{Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::thread;
    use std::time::Duration;

    let slot = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let path = slot.path().join("job.sock");
    let artifacts = tempfile::tempdir().unwrap();
    let run = || {
        Command::new(DRIVER)
            .arg("isolated")
            .arg(&path)
            .arg(artifacts.path())
            .output()
            .unwrap()
    };
    fs::write(&path, b"existing").unwrap();
    let occupied = run();
    assert!(!occupied.status.success());
    assert!(occupied.stdout.is_empty());
    assert_eq!(fs::read(&path).unwrap(), b"existing");
    fs::remove_file(&path).unwrap();

    let endpoint = path.clone();
    let worker = thread::spawn(move || {
        let mut peer = connect_to_fixture_slot(&endpoint);
        peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut request = Vec::new();
        peer.read_to_end(&mut request).unwrap();
        assert!(request.starts_with(b"{\"schema_version\":1,\"operation\":\"sales.preview\"}\n"));
        peer.write_all(b"{\"schema_version\":1,\"result\":\"sales.preview\"}\n{}\n")
            .unwrap();
    });
    let forged = run();
    worker.join().unwrap();
    assert!(!forged.status.success());
    assert!(forged.stdout.is_empty());
    assert!(String::from_utf8_lossy(&forged.stderr).contains("reviewed fixture"));
    assert!(!path.exists());
    assert!(preview_blobs(artifacts.path()).is_empty());
    let conn = Connection::open(artifacts.path().join("runs.sqlite3")).unwrap();
    let failed: i64 = conn
        .query_row(
            "SELECT count(*) FROM runs WHERE state = 'failed' AND artifact_id IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(failed, 2);
}

#[test]
fn cancel_requires_an_existing_journal_and_a_positive_run_id() {
    let directory = tempfile::tempdir().unwrap();
    for args in [vec![], vec!["0"], vec!["1", "extra"]] {
        let rejected = Command::new(DRIVER)
            .arg("cancel")
            .arg(directory.path())
            .args(args)
            .output()
            .unwrap();
        assert!(!rejected.status.success());
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("usage"));
    }
    let missing = Command::new(DRIVER)
        .arg("cancel")
        .arg(directory.path())
        .arg("1")
        .output()
        .unwrap();
    assert!(!missing.status.success());
    assert!(!directory.path().join("runs.sqlite3").exists());
}

#[cfg(unix)]
#[test]
fn cancel_stops_a_stalled_worker_and_persists_a_cancelled_run() {
    use std::fs::{self, Permissions};
    use std::io::{Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::process::Stdio;
    use std::thread;
    use std::time::{Duration, Instant};

    let directory = tempfile::tempdir().unwrap();
    let slot = directory.path().join("slot");
    fs::create_dir(&slot).unwrap();
    fs::set_permissions(&slot, Permissions::from_mode(0o700)).unwrap();
    let socket = slot.join("job.sock");
    let mut run = RunningFixture(
        Command::new(DRIVER)
            .arg("isolated")
            .arg(&socket)
            .arg(directory.path())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut peer = connect_to_fixture_slot(&socket);
    peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut request = Vec::new();
    peer.read_to_end(&mut request).unwrap();
    assert!(request.starts_with(b"{\"schema_version\":1,\"operation\":\"sales.preview\"}\n"));
    peer.write_all(b"partial response").unwrap();

    let cancel = || {
        Command::new(DRIVER)
            .arg("cancel")
            .arg(directory.path())
            .arg("1")
            .output()
            .unwrap()
    };
    let requested = cancel();
    assert!(requested.status.success(), "{:?}", requested);
    assert_eq!(requested.stdout, b"Cancellation requested for run 1.\n");
    let deadline = Instant::now() + Duration::from_secs(5);
    let stopped = loop {
        if let Some(status) = run.0.try_wait().unwrap() {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "cancelled fixture remained active"
        );
        thread::sleep(Duration::from_millis(5));
    };
    assert!(!stopped.success());
    let mut stdout = Vec::new();
    run.0
        .stdout
        .take()
        .unwrap()
        .read_to_end(&mut stdout)
        .unwrap();
    assert!(stdout.is_empty());
    let mut stderr = String::new();
    run.0
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    assert!(stderr.contains("run 1 cancelled"));
    assert!(!socket.exists());
    assert!(preview_blobs(directory.path()).is_empty());

    let history = Command::new(DRIVER)
        .arg("history")
        .arg(directory.path())
        .output()
        .unwrap();
    assert!(history.status.success());
    let rows: Value = serde_json::from_slice(&history.stdout).unwrap();
    assert_eq!(rows[0]["status"], "cancelled");
    assert!(rows[0]["artifact_id"].is_null());
    let terminal = cancel();
    assert!(!terminal.status.success());
    assert!(String::from_utf8_lossy(&terminal.stderr).contains("not running"));
}

#[cfg(unix)]
#[test]
fn recovers_a_terminated_driver_and_dispatches_the_next_saved_request() {
    use std::fs::{self, Permissions};
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Stdio;
    use std::time::Duration;

    use oouu_core::artifact::ArtifactStore;
    use oouu_core::demos::Demo;
    use oouu_core::journal::history::{RunHistory, RunStatus};
    use oouu_core::journal::queue::{Enqueue, RequestKey, enqueue};
    use oouu_core::journal::{RunCompletion, RunJournal};

    let directory = tempfile::tempdir().unwrap();
    let slot = tempfile::tempdir().unwrap();
    fs::set_permissions(slot.path(), Permissions::from_mode(0o700)).unwrap();
    let socket = slot.path().join("job.sock");
    let database = directory.path().join("runs.sqlite3");
    let mut driver = RunningFixture(
        Command::new(DRIVER)
            .arg("isolated")
            .arg(&socket)
            .arg(directory.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut peer = connect_to_fixture_slot(&socket);
    peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut request = Vec::new();
    peer.read_to_end(&mut request).unwrap();
    assert!(request.starts_with(b"{\"schema_version\":1,\"operation\":\"sales.preview\"}\n"));
    let db = Connection::open(&database).unwrap();
    let leases = || {
        db.prepare("SELECT run_id, generation, active FROM run_leases ORDER BY generation")
            .unwrap()
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    assert_eq!(leases(), [(1, 1, true)]);

    let demo = Demo::find("monthly-spending").unwrap();
    let key = RequestKey::parse("f0000000000000000000000000000002").unwrap();
    assert_eq!(
        enqueue(&database, demo, &key).unwrap(),
        Enqueue::Accepted(2)
    );

    driver.0.kill().unwrap();
    assert!(!driver.0.wait().unwrap().success());
    let mut output = Vec::new();
    driver
        .0
        .stdout
        .take()
        .unwrap()
        .read_to_end(&mut output)
        .unwrap();
    assert!(output.is_empty());
    assert!(preview_blobs(directory.path()).is_empty());

    let mut journal = RunJournal::open(&database).unwrap();
    assert_eq!(journal.recover_interrupted().unwrap(), 1);
    assert_eq!(leases(), [(1, 1, false)]);
    let saved = RunHistory::open(&database).unwrap();
    assert_eq!(
        saved.get(1).unwrap().unwrap().status,
        RunStatus::Interrupted
    );
    assert_eq!(saved.get(2).unwrap().unwrap().status, RunStatus::Queued);
    let step: String = Connection::open(&database)
        .unwrap()
        .query_row(
            "SELECT state FROM step_attempts WHERE run_id = 1 AND state = 'interrupted'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(step, "interrupted");

    let store = ArtifactStore::open(directory.path()).unwrap();
    assert_eq!(
        journal.dispatch_next_demo(&store).unwrap(),
        Some(RunCompletion::Recorded(2))
    );
    assert_eq!(leases(), [(1, 1, false), (2, 2, false)]);
    let RunStatus::Succeeded(artifact) = saved.get(2).unwrap().unwrap().status else {
        panic!("the queued demo did not complete after recovery");
    };
    let report: Value = serde_json::from_slice(&store.read(artifact).unwrap()).unwrap();
    assert_eq!(report["template"], "monthly-spending");
    assert_eq!(
        enqueue(&database, demo, &key).unwrap(),
        Enqueue::Accepted(2)
    );
}

#[cfg(unix)]
#[test]
fn a_stalled_fixture_stops_at_lease_expiry_and_leaves_no_preview() {
    use std::fs::Permissions;
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Stdio;
    use std::thread;
    use std::time::{Duration, Instant};

    let directory = tempfile::tempdir().unwrap();
    let slot = tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let socket = slot.path().join("worker.sock");
    let mut driver = RunningFixture(
        Command::new(DRIVER)
            .arg("isolated")
            .arg(&socket)
            .arg(directory.path())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut peer = connect_to_fixture_slot(&socket);
    peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut request = Vec::new();
    peer.read_to_end(&mut request).unwrap();
    assert!(!request.is_empty());
    let db = Connection::open(directory.path().join("runs.sqlite3")).unwrap();
    assert_eq!(
        db.execute(
            "UPDATE run_leases SET expires_at_ms = 0 WHERE active = 1",
            []
        )
        .unwrap(),
        1
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = driver.0.try_wait().unwrap() {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "fixture retained its socket after expiry"
        );
        thread::sleep(Duration::from_millis(5));
    };
    assert!(!status.success());
    let mut output = Vec::new();
    driver
        .0
        .stdout
        .take()
        .unwrap()
        .read_to_end(&mut output)
        .unwrap();
    assert!(output.is_empty());
    let mut error = String::new();
    driver
        .0
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut error)
        .unwrap();
    assert!(error.contains("run 1 interrupted after its worker lease expired"));
    assert!(!socket.exists());
    assert!(preview_blobs(directory.path()).is_empty());
    let attempts = db
        .prepare("SELECT step_id, state FROM step_attempts ORDER BY id")
        .unwrap()
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        attempts,
        [
            ("select".into(), "succeeded".into()),
            ("summarize".into(), "interrupted".into()),
        ]
    );
    let outcome: (String, bool) = db.query_row(
        "SELECT runs.failure_reason, run_leases.active FROM runs JOIN run_leases ON run_leases.run_id = runs.id",
        [], |row| Ok((row.get(0)?, row.get(1)?)),
    ).unwrap();
    assert_eq!(outcome, ("lease_expired".into(), false));
}

#[test]
fn stores_only_successful_previews_when_given_an_artifact_directory() {
    let directory = tempfile::tempdir().unwrap();
    let failed = Command::new(DRIVER)
        .arg("/usr/bin/false")
        .arg(directory.path())
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert!(preview_blobs(directory.path()).is_empty());

    let mut previews = Vec::new();
    for _ in 0..2 {
        let result = Command::new(DRIVER)
            .arg("/usr/bin/python3")
            .arg(directory.path())
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        previews.push(result.stdout);
    }
    let entries = preview_blobs(directory.path());
    assert_eq!(entries.len(), 1);
    assert_eq!(std::fs::read(&entries[0]).unwrap(), previews[0]);
    assert_eq!(previews[0], previews[1]);

    let reference = entries[0].file_stem().unwrap().to_str().unwrap();
    let conn = Connection::open(directory.path().join("runs.sqlite3")).unwrap();

    let steps: Vec<(i64, String, String)> = conn
        .prepare("SELECT run_id, step_id, state FROM step_attempts ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let observed: Vec<_> = steps
        .iter()
        .map(|(run, step, state)| (*run, step.as_str(), state.as_str()))
        .collect();
    assert_eq!(
        observed,
        [
            (1, "select", "succeeded"),
            (1, "summarize", "failed"),
            (2, "select", "succeeded"),
            (2, "summarize", "succeeded"),
            (2, "preview", "succeeded"),
            (3, "select", "succeeded"),
            (3, "summarize", "succeeded"),
            (3, "preview", "succeeded"),
        ]
    );
    let rows: Vec<(String, Option<String>)> = conn
        .prepare("SELECT state, artifact_id FROM runs ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        [
            ("failed".into(), None),
            ("succeeded".into(), Some(reference.to_owned())),
            ("succeeded".into(), Some(reference.to_owned())),
        ]
    );
}

#[test]
fn replays_the_saved_preview_in_a_new_process_and_rejects_tampering() {
    let directory = tempfile::tempdir().unwrap();
    let preview = Command::new(DRIVER)
        .arg("/usr/bin/python3")
        .arg(directory.path())
        .output()
        .unwrap();
    assert!(preview.status.success());
    let saved = preview_blobs(directory.path()).pop().unwrap();
    let digest = saved.file_stem().unwrap();
    let replay = || {
        Command::new(DRIVER)
            .arg("replay")
            .arg(directory.path())
            .arg(digest)
            .output()
            .unwrap()
    };
    let reopened = replay();
    assert!(
        reopened.status.success(),
        "{}",
        String::from_utf8_lossy(&reopened.stderr)
    );
    assert_eq!(reopened.stdout, preview.stdout);

    std::fs::write(&saved, b"corrupt preview").unwrap();
    let corrupt = replay();
    assert!(!corrupt.status.success());
    assert!(corrupt.stdout.is_empty());
    assert!(String::from_utf8_lossy(&corrupt.stderr).contains("do not match the address"));
}

#[test]
fn copies_a_sales_history_and_replays_it_from_a_recovery_directory() {
    let source = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    let saved = Command::new(DRIVER)
        .arg("/usr/bin/python3")
        .arg(source.path())
        .output()
        .unwrap();
    assert!(saved.status.success());
    let duplicate = |path: &Path| {
        let result = Command::new(DRIVER)
            .arg("copy-state")
            .arg(path)
            .arg(output.path())
            .output()
            .unwrap();
        assert!(result.status.success(), "{:?}", result);
        PathBuf::from(String::from_utf8(result.stdout).unwrap().trim_end())
    };
    let backup = duplicate(source.path());
    let restored = duplicate(&backup);
    assert_ne!(backup, restored);
    let preview = Command::new(DRIVER)
        .arg("replay-run")
        .arg(restored)
        .arg("1")
        .output()
        .unwrap();
    assert!(preview.status.success());
    assert_eq!(preview.stdout, saved.stdout);
    let refused = Command::new(DRIVER)
        .arg("copy-state")
        .arg(source.path())
        .arg(output.path())
        .arg("surplus")
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(refused.stdout.is_empty());
    assert_eq!(std::fs::read_dir(output.path()).unwrap().count(), 2);
}

#[test]
fn recovery_cli_refuses_active_writers_and_recovers_abandoned_runs() {
    use oouu_core::journal::RunJournal;

    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    let recover = || {
        Command::new(DRIVER)
            .arg("recover")
            .arg(directory.path())
            .output()
            .unwrap()
    };
    let missing = recover();
    assert!(!missing.status.success());
    assert!(!database.exists());

    {
        let mut journal = RunJournal::open(&database).unwrap();
        let _running = journal.begin("sales", b"workflow").unwrap();
        let busy = recover();
        assert!(!busy.status.success());
        assert!(String::from_utf8_lossy(&busy.stderr).contains("WriterActive"));
    }
    let recovered = recover();
    assert!(recovered.status.success());
    assert_eq!(recovered.stdout, b"Recovered 1 interrupted runs.\n");
    assert!(preview_blobs(directory.path()).is_empty());
    let repeated = recover();
    assert!(repeated.status.success());
    assert_eq!(repeated.stdout, b"Recovered 0 interrupted runs.\n");
}

#[test]
fn lists_journal_history_and_replays_by_completed_run_id() {
    let directory = tempfile::tempdir().unwrap();
    let success = Command::new(DRIVER)
        .arg("/usr/bin/python3")
        .arg(directory.path())
        .output()
        .unwrap();
    assert!(success.status.success());
    let failure = Command::new(DRIVER)
        .arg("/usr/bin/false")
        .arg(directory.path())
        .output()
        .unwrap();
    assert!(!failure.status.success());
    let history = Command::new(DRIVER)
        .arg("history")
        .arg(directory.path())
        .output()
        .unwrap();
    assert!(history.status.success());
    let history: Value = serde_json::from_slice(&history.stdout).unwrap();
    assert_eq!(history[0]["status"], "failed");
    assert_eq!(history[1]["status"], "succeeded");
    let replay = |id| {
        Command::new(DRIVER)
            .arg("replay-run")
            .arg(directory.path())
            .arg(id)
            .output()
            .unwrap()
    };
    let complete = replay("1");
    assert!(complete.status.success());
    assert_eq!(complete.stdout, success.stdout);
    for invalid in ["0", "2", "3"] {
        let refused = replay(invalid);
        assert!(!refused.status.success());
        assert!(refused.stdout.is_empty());
    }
}

#[test]
fn rejects_surplus_cli_arguments_before_replaying_or_recovering() {
    use oouu_core::journal::RunJournal;

    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    let mut journal = RunJournal::open(&database).unwrap();
    let _running = journal.begin("sales", b"workflow").unwrap();
    drop(journal);

    let hash = "0".repeat(64);
    for (mode, args) in [
        ("history", vec!["extra"]),
        ("replay", vec![&hash, "extra"]),
        ("replay-run", vec!["1", "extra"]),
        ("recover", vec!["extra"]),
    ] {
        let refused = Command::new(DRIVER)
            .arg(mode)
            .arg(directory.path())
            .args(args)
            .output()
            .unwrap();
        assert!(!refused.status.success(), "{mode}");
        assert!(refused.stdout.is_empty(), "{mode}");
        assert!(String::from_utf8_lossy(&refused.stderr).contains("usage: sales_fixture"));
    }

    let recovered = Command::new(DRIVER)
        .arg("recover")
        .arg(directory.path())
        .output()
        .unwrap();
    assert!(recovered.status.success());
    assert_eq!(recovered.stdout, b"Recovered 1 interrupted runs.\n");
}

#[test]
fn confirms_the_fixture_mapping_before_dispatching() {
    let run = |column: &str| {
        Command::new(DRIVER)
            .args(["confirmed", "/usr/bin/python3", column])
            .output()
            .unwrap()
    };
    let rejected = run("order_id");
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("confirmed amount column"));

    let confirmed = run("amount");
    assert!(confirmed.status.success());
    let preview: Value = serde_json::from_slice(&confirmed.stdout).unwrap();
    assert_eq!(preview["total"], "10.00");
    assert_eq!(preview["draft"]["state"], "DRAFT");
}
