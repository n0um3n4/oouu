use oouu_core::artifact::ArtifactStore;
use oouu_core::demos::Demo;
use oouu_core::journal::backup::copy_state;
use oouu_core::journal::history::{RunHistory, RunStatus};
use oouu_core::journal::queue::{DemoRequest, Enqueue, RequestKey, enqueue};
use oouu_core::journal::{CancellationRequest, RunCompletion, RunJournal, request_cancellation};
use rusqlite::Connection;

fn key(index: u32) -> RequestKey {
    RequestKey::parse(&format!("{index:032x}")).unwrap()
}

#[test]
fn retry_preserves_the_interrupted_run_and_survives_a_state_copy() {
    let directory = tempfile::tempdir().unwrap();
    let backups = tempfile::tempdir().unwrap();
    let path = directory.path().join("runs.sqlite3");
    let store = ArtifactStore::open(directory.path()).unwrap();
    let mut owner = RunJournal::open(&path).unwrap();
    let demo = Demo::find("repair-quotes").unwrap();
    assert_eq!(enqueue(&path, demo, &key(1)).unwrap(), Enqueue::Accepted(1));
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TRIGGER expire_demo AFTER INSERT ON run_leases BEGIN
           UPDATE run_leases SET expires_at_ms = 0 WHERE generation = NEW.generation;
         END;",
    )
    .unwrap();
    assert_eq!(
        owner.dispatch_next_demo(&store).unwrap(),
        Some(RunCompletion::Interrupted(1))
    );
    let retry = |index| DemoRequest::Retry(1).enqueue(&path, &key(index));
    assert_eq!(retry(1).unwrap(), Enqueue::Conflict);

    db.execute_batch(
        "DROP TRIGGER expire_demo;
         CREATE TRIGGER block_retry BEFORE INSERT ON demo_jobs WHEN NEW.retry_of IS NOT NULL
         BEGIN SELECT RAISE(ABORT, 'injected retry admission failure'); END;",
    )
    .unwrap();
    assert!(retry(2).is_err());
    let history = RunHistory::open(&path).unwrap();
    let original = history.get(1).unwrap().unwrap();
    assert_eq!(original.status, RunStatus::Interrupted);
    assert!(original.retryable);
    assert!(history.get(2).unwrap().is_none());

    db.execute_batch("DROP TRIGGER block_retry").unwrap();
    assert_eq!(retry(2).unwrap(), Enqueue::Accepted(2));
    assert_eq!(retry(2).unwrap(), Enqueue::Accepted(2));
    assert_eq!(retry(3).unwrap(), Enqueue::RetryUnavailable);
    assert_eq!(enqueue(&path, demo, &key(2)).unwrap(), Enqueue::Conflict);
    assert_eq!(
        DemoRequest::Retry(2).enqueue(&path, &key(2)).unwrap(),
        Enqueue::Conflict
    );
    assert_eq!(
        DemoRequest::Retry(2).enqueue(&path, &key(3)).unwrap(),
        Enqueue::RetryUnavailable
    );
    drop(owner);

    let restored = copy_state(directory.path(), backups.path()).unwrap();
    let restored_path = restored.join("runs.sqlite3");
    let mut owner = RunJournal::open(&restored_path).unwrap();
    assert_eq!(owner.recover_interrupted().unwrap(), 0);
    let history = RunHistory::open(&restored_path).unwrap();
    let previous = history.get(1).unwrap().unwrap();
    assert_eq!(previous.status, original.status);
    assert_eq!(previous.workflow_id, original.workflow_id);
    assert!(!previous.retryable);
    let queued = history.get(2).unwrap().unwrap();
    assert_eq!(queued.status, RunStatus::Queued);
    assert_eq!(queued.retry_of, Some(1));
    assert!(!queued.retryable);
    let store = ArtifactStore::open(&restored).unwrap();
    assert_eq!(
        owner.dispatch_next_demo(&store).unwrap(),
        Some(RunCompletion::Recorded(2))
    );
    let completed = history.get(2).unwrap().unwrap();
    assert!(matches!(completed.status, RunStatus::Succeeded(_)));
    assert_eq!(completed.retry_of, Some(1));
    assert_eq!(
        DemoRequest::Retry(1)
            .enqueue(&restored_path, &key(2))
            .unwrap(),
        Enqueue::Accepted(2)
    );
    assert!(history.get(3).unwrap().is_none());
}

#[test]
fn retry_refuses_unavailable_sources_and_stale_templates() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("runs.sqlite3");
    let mut owner = RunJournal::open(&path).unwrap();
    let demo = Demo::find("repair-quotes").unwrap();
    let _ = owner.begin(demo.id, b"unregistered workflow").unwrap();
    assert_eq!(enqueue(&path, demo, &key(2)).unwrap(), Enqueue::Accepted(2));
    assert_eq!(owner.recover_interrupted().unwrap(), 1);
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "UPDATE demo_jobs SET claimed = 1 WHERE run_id = 2;
         UPDATE runs SET state = 'failed', failure_reason = 'interrupted',
                         workflow_digest = zeroblob(32) WHERE id = 2;",
    )
    .unwrap();
    let history = RunHistory::open(&path).unwrap();
    for id in [1, 2, 3] {
        assert_eq!(
            DemoRequest::Retry(id).enqueue(&path, &key(3)).unwrap(),
            Enqueue::RetryUnavailable
        );
    }
    for run in history.recent().unwrap() {
        assert_eq!(run.status, RunStatus::Interrupted);
        assert!(!run.retryable);
    }
    assert_eq!(history.recent().unwrap().len(), 2);
}

#[test]
fn queued_work_is_durable_and_a_retried_request_keeps_its_identity() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("runs.sqlite3");
    let mut journal = RunJournal::open(&path).unwrap();
    let _ = journal
        .begin("old-running-run", b"legacy workflow")
        .unwrap();
    let quote = Demo::find("repair-quotes").unwrap();
    let spending = Demo::find("monthly-spending").unwrap();
    let request = key(1);
    assert_eq!(
        enqueue(&path, quote, &request).unwrap(),
        Enqueue::Accepted(2)
    );
    assert_eq!(
        enqueue(&path, quote, &request).unwrap(),
        Enqueue::Accepted(2)
    );
    assert_eq!(
        enqueue(&path, spending, &request).unwrap(),
        Enqueue::Conflict
    );
    drop(journal);

    let mut journal = RunJournal::open(&path).unwrap();
    assert_eq!(journal.recover_interrupted().unwrap(), 1);
    let history = RunHistory::open(&path).unwrap();
    assert_eq!(
        history.get(1).unwrap().unwrap().status,
        RunStatus::Interrupted
    );
    assert_eq!(history.get(2).unwrap().unwrap().status, RunStatus::Queued);
    assert_eq!(
        request_cancellation(&path, 2).unwrap(),
        CancellationRequest::Accepted
    );
    assert_eq!(
        history.get(2).unwrap().unwrap().status,
        RunStatus::Cancelling
    );
    assert_eq!(journal.recover_interrupted().unwrap(), 0);
}

#[test]
fn enqueue_rolls_back_all_records_on_failure_and_bounds_pending_work() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("runs.sqlite3");
    drop(RunJournal::open(&path).unwrap());
    assert!(RequestKey::parse("short").is_none());
    assert!(RequestKey::parse(&"A".repeat(32)).is_none());
    let demo = Demo::find("repair-quotes").unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_demo BEFORE INSERT ON demo_jobs
         BEGIN SELECT RAISE(ABORT, 'injected queue failure'); END;",
    )
    .unwrap();
    assert!(enqueue(&path, demo, &key(1)).is_err());
    assert!(
        RunHistory::open(&path)
            .unwrap()
            .recent()
            .unwrap()
            .is_empty()
    );
    db.execute_batch("DROP TRIGGER reject_demo;").unwrap();
    for index in 1..=16 {
        assert_eq!(
            enqueue(&path, demo, &key(index)).unwrap(),
            Enqueue::Accepted(i64::from(index))
        );
    }
    assert_eq!(enqueue(&path, demo, &key(17)).unwrap(), Enqueue::Full);
    assert_eq!(enqueue(&path, demo, &key(1)).unwrap(), Enqueue::Accepted(1));
}

#[test]
fn dispatcher_journals_verified_stages_and_skips_cancellations_and_stale_inputs() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("runs.sqlite3");
    let store = ArtifactStore::open(directory.path()).unwrap();
    let mut owner = RunJournal::open(&path).unwrap();
    let demo = Demo::find("repair-quotes").unwrap();
    for id in 1..=3 {
        assert_eq!(
            enqueue(&path, demo, &key(id)).unwrap(),
            Enqueue::Accepted(i64::from(id))
        );
    }
    request_cancellation(&path, 2).unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute(
        "UPDATE runs SET workflow_digest = zeroblob(32) WHERE id = 3",
        [],
    )
    .unwrap();

    assert_eq!(
        owner.dispatch_next_demo(&store).unwrap(),
        Some(RunCompletion::Recorded(1))
    );
    assert_eq!(
        owner.dispatch_next_demo(&store).unwrap(),
        Some(RunCompletion::Cancelled(2))
    );
    assert_eq!(
        owner.dispatch_next_demo(&store).unwrap(),
        Some(RunCompletion::Recorded(3))
    );
    assert_eq!(owner.dispatch_next_demo(&store).unwrap(), None);
    let history = RunHistory::open(&path).unwrap();
    let RunStatus::Succeeded(artifact) = history.get(1).unwrap().unwrap().status else {
        panic!("verified demo should have an artifact");
    };
    let content: serde_json::Value =
        serde_json::from_slice(&store.read(artifact).unwrap()).unwrap();
    assert_eq!(content["template"], "repair-quotes");
    assert_eq!(
        history.get(3).unwrap().unwrap().status,
        RunStatus::DemoRevisionChanged
    );
    let mut query = db
        .prepare("SELECT run_id, state FROM step_attempts ORDER BY id")
        .unwrap();
    let attempts = query
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(attempts, vec![(1, "succeeded".to_owned()); 3]);
}
