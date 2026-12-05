//! Durable requests for the allowlisted bundled workflows.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

use super::leases::RunLease;
use crate::artifact::ArtifactStore;
use crate::demos::{Demo, compile_demo_plan};
use crate::journal::{
    JournalError, RunCompletion, RunJournal, RunOutcome, RunningRun, SCHEMA_VERSION, append_event,
    insert_run, open_control,
};

const QUEUE_LIMIT: i64 = 16;
pub(super) const RETRY_VERSION: i64 = 8;
pub(super) const RETRY_MIGRATION: &str = "ALTER TABLE demo_jobs ADD COLUMN retry_of INTEGER
    REFERENCES demo_jobs(run_id) CHECK(retry_of > 0 AND retry_of < run_id);
    CREATE UNIQUE INDEX one_demo_retry ON demo_jobs(retry_of) WHERE retry_of IS NOT NULL;";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequestKey(String);

impl RequestKey {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn parse(text: &str) -> Option<Self> {
        (text.len() == 32
            && text
                .bytes()
                .all(|digit| digit.is_ascii_digit() || (b'a'..=b'f').contains(&digit)))
        .then(|| Self(text.to_owned()))
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum Enqueue {
    Accepted(i64),
    Conflict,
    Full,
    RetryUnavailable,
}

/// A repeat of an accepted request returns its original run ID.
pub fn enqueue(path: &Path, demo: Demo, key: &RequestKey) -> Result<Enqueue, JournalError> {
    DemoRequest::Start(demo).enqueue(path, key)
}

pub enum DemoRequest {
    Start(Demo),
    Retry(i64),
}

impl DemoRequest {
    /// Bind the request key to its template or retry source and enqueue the workflow.
    pub fn enqueue(self, path: &Path, key: &RequestKey) -> Result<Enqueue, JournalError> {
        self.enqueue_with_connection(&mut open_control(path)?, key)
    }

    fn enqueue_with_connection(
        self,
        connection: &mut Connection,
        key: &RequestKey,
    ) -> Result<Enqueue, JournalError> {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let oldest = match self {
            Self::Start(_) => 5,
            Self::Retry(_) => RETRY_VERSION,
        };
        if !(oldest..=SCHEMA_VERSION).contains(&version) {
            return Err(JournalError::UnsupportedSchema(version));
        }
        let retry_column = if version >= RETRY_VERSION {
            "demo_jobs.retry_of"
        } else {
            "NULL"
        };
        let existing: Option<(i64, String, Option<i64>)> = transaction
            .query_row(
                &format!(
                    "SELECT runs.id, runs.workflow_id, {retry_column} FROM demo_jobs
                 JOIN runs ON runs.id = demo_jobs.run_id WHERE demo_jobs.request_key = ?1"
                ),
                [&key.0],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        if let Some((id, workflow, retry_of)) = existing {
            let same = match self {
                Self::Start(demo) => retry_of.is_none() && workflow == demo.id,
                Self::Retry(source) => retry_of == Some(source),
            };
            return Ok(if same {
                Enqueue::Accepted(id)
            } else {
                Enqueue::Conflict
            });
        }

        let (demo, retry_of) = match self {
            Self::Start(demo) => (demo, None),
            Self::Retry(source) => {
                let Some(demo) = retry_source(&transaction, source)? else {
                    return Ok(Enqueue::RetryUnavailable);
                };
                (demo, Some(source))
            }
        };
        let pending: i64 = transaction.query_row(
            "SELECT count(*) FROM demo_jobs WHERE claimed = 0",
            [],
            |row| row.get(0),
        )?;
        if pending >= QUEUE_LIMIT {
            return Ok(Enqueue::Full);
        }
        let id = insert_run(&transaction, demo.id, &demo.fingerprint(), "queued")?;
        if let Some(source) = retry_of {
            transaction.execute(
                "INSERT INTO demo_jobs(run_id, request_key, retry_of) VALUES (?1, ?2, ?3)",
                params![id, key.0, source],
            )?;
        } else {
            transaction.execute(
                "INSERT INTO demo_jobs(run_id, request_key) VALUES (?1, ?2)",
                params![id, key.0],
            )?;
        }
        transaction.commit()?;
        Ok(Enqueue::Accepted(id))
    }
}

fn retry_source(transaction: &Transaction<'_>, id: i64) -> Result<Option<Demo>, JournalError> {
    let stored: Option<(String, Vec<u8>)> = transaction.query_row(
        "SELECT workflow_id, workflow_digest FROM runs JOIN demo_jobs ON demo_jobs.run_id = runs.id
         WHERE runs.id = ?1 AND demo_jobs.claimed = 1 AND runs.state = 'failed'
           AND runs.cancel_requested = 0 AND runs.failure_reason IN ('interrupted', 'lease_expired')
           AND NOT EXISTS(SELECT 1 FROM demo_jobs WHERE retry_of = runs.id)",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).optional()?;
    Ok(stored.and_then(|(template, fingerprint)| current_demo(&template, &fingerprint)))
}

pub(super) fn current_demo(template: &str, fingerprint: &[u8]) -> Option<Demo> {
    Demo::find(template).filter(|demo| demo.fingerprint() == fingerprint)
}

struct ClaimedDemo<'journal> {
    run: RunningRun<'journal>,
    template: String,
    fingerprint: Vec<u8>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum DemoDispatch {
    Idle,
    Settled(RunCompletion),
    StorageExhausted,
}

/// Owns the journal while dispatching and recovering bundled workflows.
pub struct DemoDispatcher {
    journal: RunJournal,
    needs_recovery: bool,
}

impl DemoDispatcher {
    pub fn new(mut journal: RunJournal) -> Result<Self, JournalError> {
        journal.recover_interrupted()?;
        Ok(Self {
            journal,
            needs_recovery: false,
        })
    }

    pub fn dispatch(&mut self, artifacts: &ArtifactStore) -> Result<DemoDispatch, JournalError> {
        let result = (|| {
            if self.needs_recovery {
                self.journal.recover_interrupted()?;
            }
            self.journal.dispatch_next_demo(artifacts)
        })();
        match result {
            Ok(completion) => {
                self.needs_recovery = false;
                Ok(completion.map_or(DemoDispatch::Idle, DemoDispatch::Settled))
            }
            Err(error) if error.is_storage_exhausted() => {
                self.needs_recovery = true;
                Ok(DemoDispatch::StorageExhausted)
            }
            Err(error) => Err(error),
        }
    }
}

impl RunJournal {
    /// Dispatch at most one job while this journal holds its exclusive writer lock.
    pub fn dispatch_next_demo(
        &mut self,
        artifacts: &ArtifactStore,
    ) -> Result<Option<RunCompletion>, JournalError> {
        self.claim_demo()?
            .map(|job| job.execute(artifacts))
            .transpose()
    }

    fn claim_demo(&mut self) -> Result<Option<ClaimedDemo<'_>>, JournalError> {
        let ready = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM demo_jobs JOIN runs ON runs.id = demo_jobs.run_id
             WHERE demo_jobs.claimed = 0 AND runs.state = 'running')",
            [],
            |row| row.get::<_, bool>(0),
        )?;
        if !ready {
            return Ok(None);
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let next: Option<(i64, String, Vec<u8>)> = transaction
            .query_row(
                "SELECT runs.id, runs.workflow_id, runs.workflow_digest FROM demo_jobs
             JOIN runs ON runs.id = demo_jobs.run_id
             WHERE demo_jobs.claimed = 0 AND runs.state = 'running'
             ORDER BY demo_jobs.run_id LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((id, template, fingerprint)) = next else {
            return Ok(None);
        };
        let changed = transaction.execute(
            "UPDATE demo_jobs SET claimed = 1 WHERE run_id = ?1 AND claimed = 0",
            [id],
        )?;
        if changed != 1 {
            return Err(JournalError::InvalidTransition);
        }
        let lease = RunLease::claim(
            &transaction,
            id,
            compile_demo_plan()?.plan().timeout_seconds(),
        )?;
        append_event(&transaction, id, "running", None, None)?;
        transaction.commit()?;
        Ok(Some(ClaimedDemo {
            run: RunningRun {
                journal: self,
                lease,
            },
            template,
            fingerprint,
        }))
    }
}

impl ClaimedDemo<'_> {
    fn execute(mut self, artifacts: &ArtifactStore) -> Result<RunCompletion, JournalError> {
        match self.run.cancellation_requested() {
            Ok(false) => {}
            Ok(true) | Err(JournalError::LeaseExpired) => {
                return self.run.finish(RunOutcome::Failed);
            }
            Err(error) => return Err(error),
        }
        let Some(demo) = current_demo(&self.template, &self.fingerprint) else {
            return self.run.finish(RunOutcome::DemoRevisionChanged);
        };
        let result = demo.report(Some(&mut self.run)).and_then(|report| {
            let bytes = serde_json::to_vec(&report)?;
            artifacts.publish(&bytes)
        });
        let outcome = match result {
            Ok(reference) => RunOutcome::Succeeded(reference.id),
            Err(error) => {
                let error = error
                    .downcast::<JournalError>()
                    .unwrap_or_else(JournalError::Io);
                if error.is_storage_exhausted() {
                    return Err(error);
                }
                RunOutcome::Failed
            }
        };
        self.run.finish(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::history::{RunHistory, RunStatus};

    #[test]
    fn a_full_journal_retires_uncommitted_work_and_preserves_the_queue() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("runs.sqlite3");
        let store = ArtifactStore::open(root.path()).unwrap();
        let mut dispatcher = DemoDispatcher::new(RunJournal::open(&path).unwrap()).unwrap();
        let demo = Demo::find("repair-quotes").unwrap();
        for id in 1..=2 {
            let key = RequestKey::parse(&format!("{id:032x}")).unwrap();
            assert_eq!(enqueue(&path, demo, &key).unwrap(), Enqueue::Accepted(id));
        }
        let connection = &dispatcher.journal.connection;
        connection
            .execute_batch(
                "CREATE TABLE padding (bytes BLOB);
             CREATE TRIGGER grow_on_finish BEFORE UPDATE OF state ON runs
             WHEN NEW.id = 1 AND NEW.state IN ('succeeded', 'failed')
             BEGIN INSERT INTO padding VALUES (zeroblob(131072)); END;",
            )
            .unwrap();
        let pages: i64 = connection
            .pragma_query_value(None, "page_count", |row| row.get(0))
            .unwrap();
        connection
            .pragma_update(None, "max_page_count", pages)
            .unwrap();

        let history = RunHistory::open(&path).unwrap();
        for _ in 0..2 {
            assert_eq!(
                dispatcher.dispatch(&store).unwrap(),
                DemoDispatch::StorageExhausted
            );
            assert_eq!(history.get(1).unwrap().unwrap().status, RunStatus::Running);
            assert_eq!(history.get(2).unwrap().unwrap().status, RunStatus::Queued);
        }
        let connection = &dispatcher.journal.connection;
        let steps: i64 = connection
            .query_row(
                "SELECT count(*) FROM step_attempts WHERE run_id = 1 AND state = 'succeeded'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(steps, 3);
        connection
            .execute_batch("DROP TRIGGER grow_on_finish")
            .unwrap();

        assert_eq!(
            dispatcher.dispatch(&store).unwrap(),
            DemoDispatch::Settled(RunCompletion::Recorded(2))
        );
        let abandoned = history.get(1).unwrap().unwrap();
        assert_eq!(abandoned.status, RunStatus::Interrupted);
        assert!(abandoned.retryable);
        assert!(matches!(
            history.get(2).unwrap().unwrap().status,
            RunStatus::Succeeded(_)
        ));
        assert_eq!(dispatcher.dispatch(&store).unwrap(), DemoDispatch::Idle);

        dispatcher
            .journal
            .connection
            .execute_batch(
                "CREATE TRIGGER grow_on_step BEFORE UPDATE OF state ON step_attempts
             WHEN NEW.state = 'succeeded'
             BEGIN INSERT INTO padding VALUES (zeroblob(131072)); END;",
            )
            .unwrap();
        let key = RequestKey::parse("00000000000000000000000000000003").unwrap();
        assert_eq!(enqueue(&path, demo, &key).unwrap(), Enqueue::Accepted(3));
        assert_eq!(
            dispatcher.dispatch(&store).unwrap(),
            DemoDispatch::StorageExhausted
        );
        assert_eq!(history.get(3).unwrap().unwrap().status, RunStatus::Running);
        dispatcher
            .journal
            .connection
            .execute_batch("DROP TRIGGER grow_on_step")
            .unwrap();
        assert_eq!(dispatcher.dispatch(&store).unwrap(), DemoDispatch::Idle);
        assert_eq!(
            history.get(3).unwrap().unwrap().status,
            RunStatus::Interrupted
        );
        let step: String = dispatcher
            .journal
            .connection
            .query_row(
                "SELECT state FROM step_attempts WHERE run_id = 3",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(step, "interrupted");
    }

    #[test]
    fn a_full_journal_rolls_back_admission_and_preserves_the_request_key() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("runs.sqlite3");
        let mut owner = RunJournal::open(&path).unwrap();
        owner
            .connection
            .execute_batch(
                "CREATE TABLE padding (bytes BLOB);
             CREATE TRIGGER grow_on_enqueue BEFORE INSERT ON demo_jobs
             BEGIN INSERT INTO padding VALUES (zeroblob(131072)); END;",
            )
            .unwrap();
        let pages: i64 = owner
            .connection
            .pragma_query_value(None, "page_count", |row| row.get(0))
            .unwrap();
        owner
            .connection
            .pragma_update(None, "max_page_count", pages)
            .unwrap();

        let demo = Demo::find("repair-quotes").unwrap();
        let key = RequestKey::parse("00000000000000000000000000000001").unwrap();
        let error = DemoRequest::Start(demo)
            .enqueue_with_connection(&mut owner.connection, &key)
            .unwrap_err();
        assert!(error.is_storage_exhausted(), "{error}");
        let history = RunHistory::open(&path).unwrap();
        assert!(history.recent().unwrap().is_empty());
        let events: i64 = owner
            .connection
            .query_row("SELECT count(*) FROM run_events", [], |row| row.get(0))
            .unwrap();
        assert_eq!(events, 0);

        owner
            .connection
            .execute_batch("DROP TRIGGER grow_on_enqueue")
            .unwrap();
        assert_eq!(enqueue(&path, demo, &key).unwrap(), Enqueue::Accepted(1));
        assert_eq!(enqueue(&path, demo, &key).unwrap(), Enqueue::Accepted(1));
        assert_eq!(history.recent().unwrap().len(), 1);
    }

    #[test]
    fn abandoned_claim_is_interrupted_without_consuming_the_next_request() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("runs.sqlite3");
        let mut owner = RunJournal::open(&path).unwrap();
        let demo = Demo::find("family-week").unwrap();
        for id in 1..=2 {
            let key = RequestKey::parse(&format!("{id:032x}")).unwrap();
            assert_eq!(enqueue(&path, demo, &key).unwrap(), Enqueue::Accepted(id));
        }
        {
            let claim = owner.claim_demo().unwrap().unwrap();
            assert_eq!(claim.run.lease.run_id, 1);
            assert!(matches!(
                RunJournal::open(&path),
                Err(JournalError::WriterActive)
            ));
        }
        drop(owner);
        let mut restarted = RunJournal::open(&path).unwrap();
        assert_eq!(restarted.recover_interrupted().unwrap(), 1);
        let history = RunHistory::open(&path).unwrap();
        assert_eq!(
            history.get(1).unwrap().unwrap().status,
            RunStatus::Interrupted
        );
        assert_eq!(history.get(2).unwrap().unwrap().status, RunStatus::Queued);
    }

    #[test]
    fn a_failed_claim_leaves_the_job_queued_and_an_expired_claim_is_settled() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("runs.sqlite3");
        let mut owner = RunJournal::open(&path).unwrap();
        let artifacts = ArtifactStore::open(root.path()).unwrap();
        let demo = Demo::find("family-week").unwrap();
        let key = RequestKey::parse("00000000000000000000000000000001").unwrap();
        assert_eq!(enqueue(&path, demo, &key).unwrap(), Enqueue::Accepted(1));
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TRIGGER block_claim BEFORE INSERT ON run_events
             BEGIN SELECT RAISE(ABORT, 'injected claim failure'); END;",
        )
        .unwrap();
        assert!(owner.dispatch_next_demo(&artifacts).is_err());
        let history = RunHistory::open(&path).unwrap();
        assert_eq!(history.get(1).unwrap().unwrap().status, RunStatus::Queued);
        let leases: i64 = db
            .query_row("SELECT count(*) FROM run_leases", [], |row| row.get(0))
            .unwrap();
        assert_eq!(leases, 0);

        db.execute_batch(
            "DROP TRIGGER block_claim;
             CREATE TRIGGER expire_claim AFTER INSERT ON run_leases
             BEGIN UPDATE run_leases SET expires_at_ms = 0 WHERE generation = NEW.generation; END;",
        )
        .unwrap();
        assert_eq!(
            owner.dispatch_next_demo(&artifacts).unwrap(),
            Some(RunCompletion::Interrupted(1))
        );
        assert_eq!(
            history.get(1).unwrap().unwrap().status,
            RunStatus::Interrupted
        );
        assert_eq!(owner.dispatch_next_demo(&artifacts).unwrap(), None);
        let steps: i64 = db
            .query_row("SELECT count(*) FROM step_attempts", [], |row| row.get(0))
            .unwrap();
        assert_eq!(steps, 0);
    }
}
