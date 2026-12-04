use std::path::Path;

use oouu_core::artifact::ArtifactStore;
use oouu_core::demos::Demo;
use oouu_core::journal::backup::copy_state;
use oouu_core::journal::history::{RunHistory, RunStatus};
use oouu_core::journal::queue::{DemoRequest, Enqueue, RequestKey, enqueue};
use oouu_core::journal::{
    CancellationRequest, JournalError, RunCompletion, RunJournal, RunOutcome, StepOutcome,
    request_cancellation,
};
use oouu_core::workflow::StepId;
use rusqlite::Connection;

#[test]
fn backups_capture_committed_wal_state_and_only_referenced_blobs() {
    let source = tempfile::tempdir().unwrap();
    let backups = tempfile::tempdir().unwrap();
    let database = source.path().join("runs.sqlite3");
    let mut owner = RunJournal::open(&database).unwrap();
    let reader = Connection::open(&database).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let count = || {
        reader
            .query_row("SELECT count(*) FROM runs", [], |row| row.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!(count(), 0);

    let artifacts = ArtifactStore::open(source.path()).unwrap();
    let kept = artifacts.publish(b"verified preview").unwrap();
    let orphan = artifacts.publish(b"unreferenced preview").unwrap();
    owner
        .begin("sales", b"workflow")
        .unwrap()
        .finish(RunOutcome::Succeeded(kept.id))
        .unwrap();
    let demo = Demo::find("family-week").unwrap();
    let key = RequestKey::parse("0123456789abcdef0123456789abcdef").unwrap();
    assert_eq!(
        enqueue(&database, demo, &key).unwrap(),
        Enqueue::Accepted(2)
    );
    drop(owner);
    assert_eq!(count(), 0);
    assert!(
        source
            .path()
            .join("runs.sqlite3-wal")
            .metadata()
            .unwrap()
            .len()
            > 0
    );

    let copied = copy_state(source.path(), backups.path()).unwrap();
    let mut files = std::fs::read_dir(&copied)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect::<Vec<_>>();
    files.sort();
    assert_eq!(
        files,
        [format!("{}.blob", kept.id), "runs.sqlite3".to_owned()]
    );
    let copied_store = ArtifactStore::open(&copied).unwrap();
    assert_eq!(copied_store.read(kept.id).unwrap(), b"verified preview");
    assert!(copied_store.read(orphan.id).is_err());
    let history = RunHistory::open(&copied.join("runs.sqlite3")).unwrap();
    assert_eq!(
        history.get(1).unwrap().unwrap().status,
        RunStatus::Succeeded(kept.id)
    );
    assert_eq!(history.get(2).unwrap().unwrap().status, RunStatus::Queued);
    assert_eq!(
        enqueue(&copied.join("runs.sqlite3"), demo, &key).unwrap(),
        Enqueue::Accepted(2)
    );
}

#[test]
fn refuses_active_writers_corrupt_outputs_and_foreign_key_violations() {
    let source = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    let database = source.path().join("runs.sqlite3");
    let mut owner = RunJournal::open(&database).unwrap();
    let artifact = ArtifactStore::open(source.path())
        .unwrap()
        .publish(b"original")
        .unwrap();
    owner
        .begin("sales", b"workflow")
        .unwrap()
        .finish(RunOutcome::Succeeded(artifact.id))
        .unwrap();
    assert!(matches!(
        copy_state(source.path(), output.path()),
        Err(JournalError::WriterActive)
    ));
    drop(owner);
    let blob = source.path().join(format!("{}.blob", artifact.id));
    std::fs::write(&blob, b"tampered").unwrap();
    assert!(
        matches!(copy_state(source.path(), output.path()), Err(JournalError::Io(error)) if error.kind() == std::io::ErrorKind::InvalidData)
    );
    std::fs::write(&blob, b"original").unwrap();

    let bad = Connection::open(database).unwrap();
    bad.execute_batch(
        "PRAGMA foreign_keys = OFF;
        INSERT INTO run_events(run_id, sequence, state) VALUES (50, 1, 'running');",
    )
    .unwrap();
    assert!(matches!(
        copy_state(source.path(), output.path()),
        Err(JournalError::InvalidRecord)
    ));
    bad.execute_batch("DELETE FROM run_events WHERE run_id = 50; PRAGMA user_version = 100;")
        .unwrap();
    assert!(matches!(
        copy_state(source.path(), output.path()),
        Err(JournalError::UnsupportedSchema(100))
    ));
    assert_eq!(std::fs::read_dir(output.path()).unwrap().count(), 0);
}

#[test]
fn reopens_the_projection_and_sequence_with_the_stored_artifact_reference() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    let artifact = ArtifactStore::open(directory.path())
        .unwrap()
        .publish(b"preview")
        .unwrap();
    let mut journal = RunJournal::open(&database).unwrap();
    let run = journal.begin("sales", b"workflow").unwrap();
    assert_eq!(
        run.finish(RunOutcome::Succeeded(artifact.id)).unwrap(),
        RunCompletion::Recorded(1)
    );
    journal
        .begin("sales", b"workflow")
        .unwrap()
        .finish(RunOutcome::Failed)
        .unwrap();
    drop(journal);
    RunJournal::open(&database).unwrap();

    let conn = Connection::open(database).unwrap();
    let (state, digest_bytes, reference): (String, i64, String) = conn
        .query_row(
            "SELECT state, length(workflow_digest), artifact_id FROM runs WHERE id = ?1",
            [1],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (state.as_str(), digest_bytes, reference.as_str()),
        ("succeeded", 32, artifact.id.to_string().as_str())
    );
    let events: Vec<String> = conn
        .prepare("SELECT state FROM run_events ORDER BY run_id, sequence")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(events, ["running", "succeeded", "running", "failed"]);
}

#[test]
fn a_failed_event_insert_rolls_back_the_projection() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    let mut journal = RunJournal::open(&database).unwrap();
    let run = journal.begin("sales", b"workflow").unwrap();
    let conn = Connection::open(&database).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_terminal BEFORE INSERT ON run_events
         WHEN NEW.sequence = 2 BEGIN SELECT RAISE(ABORT, 'injected write failure'); END;",
    )
    .unwrap();
    assert!(run.finish(RunOutcome::Failed).is_err());
    let state: String = conn
        .query_row("SELECT state FROM runs", [], |row| row.get(0))
        .unwrap();
    assert_eq!(state, "running");
}

#[test]
fn refuses_unsupported_schema_and_storage_without_wal() {
    assert!(matches!(
        RunJournal::open(Path::new(":memory:")),
        Err(JournalError::WalUnavailable)
    ));
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    Connection::open(&database)
        .unwrap()
        .pragma_update(None, "user_version", 10)
        .unwrap();
    assert!(matches!(
        RunJournal::open(&database),
        Err(JournalError::UnsupportedSchema(10))
    ));
}

#[test]
fn refuses_to_overwrite_a_terminal_projection() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    let mut journal = RunJournal::open(&database).unwrap();
    let run = journal.begin("sales", b"workflow").unwrap();
    let conn = Connection::open(database).unwrap();
    conn.execute("UPDATE runs SET state = 'failed'", [])
        .unwrap();
    let error = run.finish(RunOutcome::Failed).unwrap_err();
    assert!(matches!(error, JournalError::InvalidTransition));
    assert_eq!(error.to_string(), "journal run is no longer running");
    let event_count: i64 = conn
        .query_row("SELECT count(*) FROM run_events", [], |row| row.get(0))
        .unwrap();
    assert_eq!(event_count, 1);
}

#[test]
fn recovery_excludes_live_writers_and_updates_each_interrupted_run_once() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    let mut owner = RunJournal::open(&database).unwrap();
    let active = owner.begin("sales", b"workflow").unwrap();
    assert!(matches!(
        RunJournal::open(&database),
        Err(JournalError::WriterActive)
    ));
    drop(active);
    drop(owner);

    let mut recovery = RunJournal::open(&database).unwrap();
    assert_eq!(recovery.recover_interrupted().unwrap(), 1);
    assert_eq!(recovery.recover_interrupted().unwrap(), 0);
    let conn = Connection::open(&database).unwrap();
    for table in ["runs", "run_events"] {
        let count: i64 = conn.query_row(
            &format!("SELECT count(*) FROM {table} WHERE state = 'failed' AND failure_reason = 'interrupted'"),
            [], |row| row.get(0),
        ).unwrap();
        assert_eq!(count, 1);
    }
}

#[test]
fn replacement_generation_fences_a_late_step_and_result() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("runs.sqlite3");
    let mut owner = RunJournal::open(&path).unwrap();
    let mut run = owner.begin("sales", b"workflow").unwrap();
    let step = StepId::new("preview").unwrap();
    let attempt = run.begin_step(&step, "fixture.preview").unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "BEGIN IMMEDIATE;
         UPDATE run_leases SET active = 0 WHERE generation = 1;
         INSERT INTO run_leases(run_id, expires_at_ms)
         SELECT run_id, expires_at_ms FROM run_leases WHERE generation = 1;
         COMMIT;",
    )
    .unwrap();
    assert!(matches!(
        attempt.finish(StepOutcome::Succeeded),
        Err(JournalError::InvalidTransition)
    ));
    let artifact = ArtifactStore::open(root.path())
        .unwrap()
        .publish(b"late output")
        .unwrap();
    assert!(matches!(
        run.finish(RunOutcome::Succeeded(artifact.id)),
        Err(JournalError::InvalidTransition)
    ));
    let live: i64 = db
        .query_row(
            "SELECT generation FROM run_leases WHERE active = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(live, 2);
    assert_eq!(
        RunHistory::open(&path)
            .unwrap()
            .get(1)
            .unwrap()
            .unwrap()
            .status,
        RunStatus::Running
    );
}

#[test]
fn accepted_cancellation_takes_precedence_when_a_lease_expires() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("runs.sqlite3");
    let mut owner = RunJournal::open(&path).unwrap();
    let mut run = owner.begin("sales", b"workflow").unwrap();
    let step = StepId::new("preview").unwrap();
    let attempt = run.begin_step(&step, "fixture.preview").unwrap();
    assert_eq!(
        request_cancellation(&path, 1).unwrap(),
        CancellationRequest::Accepted
    );
    let db = Connection::open(&path).unwrap();
    db.execute(
        "UPDATE run_leases SET expires_at_ms = 0 WHERE active = 1",
        [],
    )
    .unwrap();
    assert_eq!(
        attempt.cancellation_requested().unwrap_err().to_string(),
        "workflow worker lease expired"
    );
    assert!(matches!(
        attempt.finish(StepOutcome::Succeeded),
        Err(JournalError::LeaseExpired)
    ));
    assert!(matches!(
        run.begin_step(&step, "fixture.preview"),
        Err(JournalError::LeaseExpired)
    ));
    let artifact = ArtifactStore::open(root.path())
        .unwrap()
        .publish(b"late output")
        .unwrap();
    assert_eq!(
        run.finish(RunOutcome::Succeeded(artifact.id)).unwrap(),
        RunCompletion::Cancelled(1)
    );
    assert_eq!(
        RunHistory::open(&path)
            .unwrap()
            .get(1)
            .unwrap()
            .unwrap()
            .status,
        RunStatus::Cancelled
    );
}

#[test]
fn refuses_to_commit_a_result_when_lease_retirement_fails() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("runs.sqlite3");
    let mut owner = RunJournal::open(&path).unwrap();
    let run = owner.begin("sales", b"workflow").unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TRIGGER block_retirement BEFORE UPDATE OF active ON run_leases
         WHEN NEW.active = 0 BEGIN SELECT RAISE(IGNORE); END;",
    )
    .unwrap();
    let artifacts = ArtifactStore::open(root.path()).unwrap();
    let candidate = artifacts.publish(b"uncommitted preview").unwrap();
    assert!(matches!(
        run.finish(RunOutcome::Succeeded(candidate.id)),
        Err(JournalError::InvalidTransition)
    ));
    let state: (String, Option<String>, i64, bool) = db
        .query_row(
            "SELECT state, artifact_id, (SELECT count(*) FROM run_events), active
         FROM runs JOIN run_leases ON run_leases.run_id = runs.id",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(state, ("running".into(), None, 1, true));
    db.execute_batch("DROP TRIGGER block_retirement").unwrap();
    assert_eq!(owner.recover_interrupted().unwrap(), 1);
}

#[test]
fn migrates_a_version_six_journal_and_preserves_its_queued_work() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("runs.sqlite3");
    let demo = Demo::find("family-week").unwrap();
    let key = RequestKey::parse("00000000000000000000000000000007").unwrap();
    {
        let mut owner = RunJournal::open(&path).unwrap();
        let _abandoned = owner.begin("sales", b"workflow").unwrap();
        assert_eq!(enqueue(&path, demo, &key).unwrap(), Enqueue::Accepted(2));
    }
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "ALTER TABLE import_receipt DROP COLUMN failure_reason;
         DROP INDEX one_demo_retry; ALTER TABLE demo_jobs DROP COLUMN retry_of;
         DROP TABLE run_leases; PRAGMA user_version = 6;",
    )
    .unwrap();
    let history = RunHistory::open(&path).unwrap();
    assert_eq!(history.get(1).unwrap().unwrap().status, RunStatus::Running);
    assert_eq!(history.get(2).unwrap().unwrap().status, RunStatus::Queued);
    assert_eq!(enqueue(&path, demo, &key).unwrap(), Enqueue::Accepted(2));
    assert!(matches!(
        DemoRequest::Retry(1).enqueue(&path, &key),
        Err(JournalError::UnsupportedSchema(6))
    ));
    let mut owner = RunJournal::open(&path).unwrap();
    assert_eq!(owner.recover_interrupted().unwrap(), 1);
    assert_eq!(
        history.get(1).unwrap().unwrap().status,
        RunStatus::Interrupted
    );
    let artifacts = ArtifactStore::open(root.path()).unwrap();
    assert_eq!(
        owner.dispatch_next_demo(&artifacts).unwrap(),
        Some(RunCompletion::Recorded(2))
    );
    let lease: (i64, bool) = db
        .query_row("SELECT run_id, active FROM run_leases", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(lease, (2, false));
}

#[test]
fn upgrades_version_one_rows_and_retains_existing_terminal_events() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    let mut journal = RunJournal::open(&database).unwrap();
    journal
        .begin("sales", b"workflow")
        .unwrap()
        .finish(RunOutcome::Failed)
        .unwrap();
    drop(journal);
    let conn = Connection::open(&database).unwrap();
    conn.execute_batch(
        "DROP TABLE run_leases;
         DROP TABLE import_receipt;
         DROP TABLE demo_jobs;
         DROP TABLE step_attempts;
         ALTER TABLE runs DROP COLUMN cancel_requested;
         ALTER TABLE runs DROP COLUMN failure_reason;
         ALTER TABLE run_events DROP COLUMN failure_reason;
         PRAGMA user_version = 1;",
    )
    .unwrap();
    let backups = tempfile::tempdir().unwrap();
    let old_copy = copy_state(directory.path(), backups.path())
        .unwrap()
        .join("runs.sqlite3");
    let backup = Connection::open(&old_copy).unwrap();
    let version: i64 = backup
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 1);
    assert_eq!(
        RunHistory::open(&old_copy)
            .unwrap()
            .get(1)
            .unwrap()
            .unwrap()
            .status,
        RunStatus::Failed
    );
    let mut journal = RunJournal::open(&database).unwrap();
    assert_eq!(journal.recover_interrupted().unwrap(), 0);
    let event: (String, Option<String>) = conn
        .query_row(
            "SELECT state, failure_reason FROM run_events WHERE sequence = 2",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(event, ("failed".into(), None));
}

#[test]
fn history_reads_committed_rows_during_a_run_and_limits_results() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    let mut owner = RunJournal::open(&database).unwrap();
    for _ in 0..52 {
        owner
            .begin("sales", b"workflow")
            .unwrap()
            .finish(RunOutcome::Failed)
            .unwrap();
    }
    {
        let _active = owner.begin("sales", b"workflow").unwrap();
        let history = RunHistory::open(&database).unwrap();
        let rows = history.recent().unwrap();
        assert_eq!(rows.len(), 50);
        assert_eq!((rows[0].id, &rows[0].status), (53, &RunStatus::Running));
        assert_eq!(rows[49].id, 4);
        assert_eq!(history.get(1).unwrap().unwrap().status, RunStatus::Failed);
        assert!(history.get(99).unwrap().is_none());
    }
    assert_eq!(owner.recover_interrupted().unwrap(), 1);
    let history = RunHistory::open(&database).unwrap();
    assert_eq!(
        history.get(53).unwrap().unwrap().status,
        RunStatus::Interrupted
    );
}

#[test]
fn history_does_not_create_or_migrate_a_journal() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    assert!(RunHistory::open(&database).is_err());
    assert!(!database.exists());
    let mut journal = RunJournal::open(&database).unwrap();
    journal
        .begin("sales", b"workflow")
        .unwrap()
        .finish(RunOutcome::Failed)
        .unwrap();
    drop(journal);
    let conn = Connection::open(&database).unwrap();
    conn.execute_batch(
        "DROP TABLE run_leases;
         DROP TABLE import_receipt;
         DROP TABLE demo_jobs;
         DROP TABLE step_attempts;
         ALTER TABLE runs DROP COLUMN cancel_requested;
         ALTER TABLE runs DROP COLUMN failure_reason;
         ALTER TABLE run_events DROP COLUMN failure_reason;
         PRAGMA user_version = 1;",
    )
    .unwrap();
    assert_eq!(
        RunHistory::open(&database).unwrap().recent().unwrap().len(),
        1
    );
    assert_eq!(
        conn.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert!(matches!(
        request_cancellation(&database, 1),
        Err(JournalError::UnsupportedSchema(1))
    ));
    conn.pragma_update(None, "user_version", 10).unwrap();
    assert!(matches!(
        RunHistory::open(&database),
        Err(JournalError::UnsupportedSchema(10))
    ));
}

#[test]
fn history_rejects_a_corrupt_artifact_reference() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    let mut journal = RunJournal::open(&database).unwrap();
    journal
        .begin("sales", b"workflow")
        .unwrap()
        .finish(RunOutcome::Failed)
        .unwrap();
    let conn = Connection::open(&database).unwrap();
    conn.execute(
        "UPDATE runs SET state = 'succeeded', artifact_id = 'bad hash'",
        [],
    )
    .unwrap();
    assert!(RunHistory::open(&database).unwrap().recent().is_err());
    conn.execute("UPDATE runs SET failure_reason = 'unrecognized'", [])
        .unwrap();
    assert!(matches!(
        RunHistory::open(&database).unwrap().get(1),
        Err(JournalError::InvalidRecord)
    ));
}

#[test]
fn recovery_preserves_completed_steps_and_marks_only_the_open_attempt() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    {
        let mut journal = RunJournal::open(&database).unwrap();
        let mut run = journal.begin("sales", b"workflow").unwrap();
        let first = StepId::new("first").unwrap();
        let second = StepId::new("second").unwrap();
        run.begin_step(&first, "fixture.first")
            .unwrap()
            .finish(StepOutcome::Succeeded)
            .unwrap();
        let _unfinished = run.begin_step(&second, "fixture.second").unwrap();
        assert!(
            run.begin_step(&StepId::new("third").unwrap(), "fixture.third")
                .is_err()
        );
        assert!(matches!(
            run.finish(RunOutcome::Failed),
            Err(JournalError::InvalidTransition)
        ));
    }
    let mut reopened = RunJournal::open(&database).unwrap();
    assert_eq!(reopened.recover_interrupted().unwrap(), 1);
    assert_eq!(reopened.recover_interrupted().unwrap(), 0);
    let conn = Connection::open(database).unwrap();
    let attempts: Vec<(String, String)> = conn
        .prepare("SELECT tool, state FROM step_attempts ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        attempts,
        [
            ("fixture.first".into(), "succeeded".into()),
            ("fixture.second".into(), "interrupted".into()),
        ]
    );
}

#[test]
fn a_failed_step_cannot_produce_a_successful_run() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    let artifact = ArtifactStore::open(directory.path())
        .unwrap()
        .publish(b"fixture")
        .unwrap();
    let mut journal = RunJournal::open(&database).unwrap();
    let mut run = journal.begin("sales", b"workflow").unwrap();
    run.begin_step(&StepId::new("first").unwrap(), "fixture.first")
        .unwrap()
        .finish(StepOutcome::Failed)
        .unwrap();
    assert!(matches!(
        run.finish(RunOutcome::Succeeded(artifact.id)),
        Err(JournalError::InvalidTransition)
    ));
}

#[test]
fn cancellation_is_idempotent_and_wins_over_a_late_result() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    assert!(request_cancellation(&database, 1).is_err());
    assert!(!database.exists());
    let mut journal = RunJournal::open(&database).unwrap();
    let mut run = journal.begin("sales", b"workflow").unwrap();
    let step = StepId::new("summarize").unwrap();
    let attempt = run.begin_step(&step, "fixture.summarize").unwrap();
    assert!(!attempt.cancellation_requested().unwrap());
    for _ in 0..2 {
        assert_eq!(
            request_cancellation(&database, 1).unwrap(),
            CancellationRequest::Accepted
        );
    }
    let history = RunHistory::open(&database).unwrap();
    assert_eq!(
        history.get(1).unwrap().unwrap().status,
        RunStatus::Cancelling
    );
    assert!(attempt.cancellation_requested().unwrap());
    attempt.finish(StepOutcome::Succeeded).unwrap();
    assert!(
        run.begin_step(&StepId::new("preview").unwrap(), "fixture.preview")
            .is_err()
    );
    let artifact = ArtifactStore::open(directory.path())
        .unwrap()
        .publish(b"late result")
        .unwrap();
    assert_eq!(
        run.finish(RunOutcome::Succeeded(artifact.id)).unwrap(),
        RunCompletion::Cancelled(1)
    );
    assert_eq!(
        history.get(1).unwrap().unwrap().status,
        RunStatus::Cancelled
    );
    assert_eq!(
        request_cancellation(&database, 1).unwrap(),
        CancellationRequest::NotRunning
    );
    let conn = Connection::open(&database).unwrap();
    let step_state: String = conn
        .query_row("SELECT state FROM step_attempts", [], |row| row.get(0))
        .unwrap();
    assert_eq!(step_state, "interrupted");
    let events: Vec<(String, Option<String>)> = conn
        .prepare("SELECT state, failure_reason FROM run_events ORDER BY sequence")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        events,
        [
            ("running".into(), None),
            ("cancel_requested".into(), None),
            ("failed".into(), Some("cancelled".into())),
        ]
    );
}

#[test]
fn a_rolled_back_request_leaves_the_run_active_and_recovery_honors_a_commit() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    let mut journal = RunJournal::open(&database).unwrap();
    let run = journal.begin("sales", b"workflow").unwrap();
    let conn = Connection::open(&database).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_cancellation BEFORE INSERT ON run_events
         WHEN NEW.state = 'cancel_requested' BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
    )
    .unwrap();
    let history = RunHistory::open(&database).unwrap();
    assert!(request_cancellation(&database, 1).is_err());
    assert_eq!(history.get(1).unwrap().unwrap().status, RunStatus::Running);
    conn.execute_batch("DROP TRIGGER fail_cancellation")
        .unwrap();
    assert_eq!(
        request_cancellation(&database, 1).unwrap(),
        CancellationRequest::Accepted
    );
    drop(run);
    drop(journal);
    let mut recovery = RunJournal::open(&database).unwrap();
    assert_eq!(recovery.recover_interrupted().unwrap(), 1);
    assert_eq!(recovery.recover_interrupted().unwrap(), 0);
    assert_eq!(
        history.get(1).unwrap().unwrap().status,
        RunStatus::Cancelled
    );
}
