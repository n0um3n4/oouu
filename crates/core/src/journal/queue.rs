//! Durable requests for the allowlisted bundled workflows.

use std::path::Path;

use rusqlite::{OptionalExtension, TransactionBehavior, params};

use super::leases::RunLease;
use crate::artifact::ArtifactStore;
use crate::demos::{Demo, compile_demo_plan};
use crate::journal::{
    JournalError, RunCompletion, RunJournal, RunOutcome, RunningRun, SCHEMA_VERSION, append_event,
    insert_run, open_control,
};

const QUEUE_LIMIT: i64 = 16;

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
}

/// A repeat of an accepted request returns its original run ID.
pub fn enqueue(path: &Path, demo: Demo, key: &RequestKey) -> Result<Enqueue, JournalError> {
    let mut connection = open_control(path)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if !(5..=SCHEMA_VERSION).contains(&version) {
        return Err(JournalError::UnsupportedSchema(version));
    }
    let existing: Option<(i64, String)> = transaction
        .query_row(
            "SELECT runs.id, runs.workflow_id FROM demo_jobs
         JOIN runs ON runs.id = demo_jobs.run_id WHERE demo_jobs.request_key = ?1",
            [&key.0],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((id, workflow)) = existing {
        return Ok(if workflow == demo.id {
            Enqueue::Accepted(id)
        } else {
            Enqueue::Conflict
        });
    }
    let pending: i64 = transaction.query_row(
        "SELECT count(*) FROM demo_jobs WHERE claimed = 0",
        [],
        |row| row.get(0),
    )?;
    if pending >= QUEUE_LIMIT {
        return Ok(Enqueue::Full);
    }
    let id = insert_run(&transaction, demo.id, &demo.fingerprint(), "queued")?;
    transaction.execute(
        "INSERT INTO demo_jobs(run_id, request_key) VALUES (?1, ?2)",
        params![id, key.0],
    )?;
    transaction.commit()?;
    Ok(Enqueue::Accepted(id))
}

struct ClaimedDemo<'journal> {
    run: RunningRun<'journal>,
    template: String,
    fingerprint: Vec<u8>,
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
        let Some(demo) = Demo::find(&self.template)
            .filter(|demo| demo.fingerprint() == self.fingerprint.as_slice())
        else {
            return self.run.finish(RunOutcome::DemoRevisionChanged);
        };
        let result = demo.report(Some(&mut self.run)).and_then(|report| {
            let bytes = serde_json::to_vec(&report)?;
            artifacts.publish(&bytes)
        });
        let outcome = match result {
            Ok(reference) => RunOutcome::Succeeded(reference.id),
            Err(_) => RunOutcome::Failed,
        };
        self.run.finish(outcome)
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::journal::history::{RunHistory, RunStatus};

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
