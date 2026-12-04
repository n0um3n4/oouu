use std::path::Path;

use oouu_core::artifact::ArtifactStore;
use oouu_core::journal::history::{RunHistory, RunStatus};
use oouu_core::journal::{
    CancellationRequest, JournalError, RunCompletion, RunJournal, RunOutcome, StepOutcome,
    request_cancellation,
};
use oouu_core::workflow::StepId;
use rusqlite::Connection;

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
        .pragma_update(None, "user_version", 6)
        .unwrap();
    assert!(matches!(
        RunJournal::open(&database),
        Err(JournalError::UnsupportedSchema(6))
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
        "DROP TABLE demo_jobs;
         DROP TABLE step_attempts;
         ALTER TABLE runs DROP COLUMN cancel_requested;
         ALTER TABLE runs DROP COLUMN failure_reason;
         ALTER TABLE run_events DROP COLUMN failure_reason;
         PRAGMA user_version = 1;",
    )
    .unwrap();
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
        "DROP TABLE demo_jobs;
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
    conn.pragma_update(None, "user_version", 6).unwrap();
    assert!(matches!(
        RunHistory::open(&database),
        Err(JournalError::UnsupportedSchema(6))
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
