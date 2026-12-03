//! Durable start and terminal observations for the local fixture runner.

use std::fmt;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, TransactionBehavior, params};
use sha2::{Digest, Sha256};

use crate::artifact::ArtifactId;

#[derive(Debug)]
pub enum JournalError {
    Sql(rusqlite::Error),
    UnsupportedSchema(i64),
    WalUnavailable,
    InvalidTransition,
}

impl fmt::Display for JournalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sql(error) => error.fmt(formatter),
            Self::UnsupportedSchema(version) => {
                write!(formatter, "unsupported journal schema {version}")
            }
            Self::WalUnavailable => formatter.write_str("SQLite WAL mode is unavailable"),
            Self::InvalidTransition => formatter.write_str("journal run is no longer running"),
        }
    }
}

impl std::error::Error for JournalError {}

impl From<rusqlite::Error> for JournalError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

pub struct RunJournal(Connection);

#[must_use]
pub struct RunningRun<'journal> {
    journal: &'journal mut RunJournal,
    id: i64,
}

pub enum RunOutcome {
    Succeeded(ArtifactId),
    Failed,
}

impl RunJournal {
    pub fn open(path: &Path) -> Result<Self, JournalError> {
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_millis(250))?;
        let mode: String =
            connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        if mode != "wal" {
            return Err(JournalError::WalUnavailable);
        }
        connection.pragma_update(None, "synchronous", "FULL")?;
        connection.pragma_update(None, "foreign_keys", true)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version =
            transaction.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))?;
        match version {
            0 => transaction.execute_batch(
                "CREATE TABLE runs (
                    id INTEGER PRIMARY KEY,
                    workflow_id TEXT NOT NULL,
                    workflow_digest BLOB NOT NULL,
                    state TEXT NOT NULL,
                    artifact_id TEXT,
                    CHECK(state IN ('running', 'succeeded', 'failed')),
                    CHECK((state = 'succeeded') = (artifact_id IS NOT NULL))
                ) STRICT;
                CREATE TABLE run_events (
                    run_id INTEGER NOT NULL REFERENCES runs(id),
                    sequence INTEGER NOT NULL,
                    state TEXT NOT NULL,
                    artifact_id TEXT,
                    PRIMARY KEY(run_id, sequence)
                ) STRICT;
                PRAGMA user_version = 1;",
            )?,
            1 => {}
            other => return Err(JournalError::UnsupportedSchema(other)),
        }
        transaction.commit()?;
        Ok(Self(connection))
    }

    pub fn begin(
        &mut self,
        workflow_id: &str,
        workflow: &[u8],
    ) -> Result<RunningRun<'_>, JournalError> {
        let digest = Sha256::digest(workflow);
        let transaction = self.0.transaction()?;
        transaction.execute(
            "INSERT INTO runs(workflow_id, workflow_digest, state) VALUES (?1, ?2, 'running')",
            params![workflow_id, &digest[..]],
        )?;
        let id = transaction.last_insert_rowid();
        transaction.execute(
            "INSERT INTO run_events(run_id, sequence, state) VALUES (?1, 1, 'running')",
            [id],
        )?;
        transaction.commit()?;
        Ok(RunningRun { journal: self, id })
    }
}

impl RunningRun<'_> {
    pub fn finish(self, outcome: RunOutcome) -> Result<i64, JournalError> {
        let (state, artifact) = match outcome {
            RunOutcome::Succeeded(id) => ("succeeded", Some(id.to_string())),
            RunOutcome::Failed => ("failed", None),
        };
        let transaction = self.journal.0.transaction()?;
        let values = params![self.id, state, artifact];
        let changed = transaction.execute(
            "UPDATE runs SET state = ?2, artifact_id = ?3 WHERE id = ?1 AND state = 'running'",
            values,
        )?;
        if changed != 1 {
            return Err(JournalError::InvalidTransition);
        }
        transaction.execute(
            "INSERT INTO run_events(run_id, sequence, state, artifact_id) VALUES (?1, 2, ?2, ?3)",
            values,
        )?;
        transaction.commit()?;
        Ok(self.id)
    }
}
