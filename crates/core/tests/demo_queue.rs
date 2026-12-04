use oouu_core::artifact::ArtifactStore;
use oouu_core::demos::Demo;
use oouu_core::journal::history::{RunHistory, RunStatus};
use oouu_core::journal::queue::{Enqueue, RequestKey, enqueue};
use oouu_core::journal::{CancellationRequest, RunCompletion, RunJournal, request_cancellation};
use rusqlite::Connection;

fn key(index: u32) -> RequestKey {
    RequestKey::parse(&format!("{index:032x}")).unwrap()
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
