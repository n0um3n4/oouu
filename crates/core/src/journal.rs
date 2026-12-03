//! Durable start and terminal observations for the local fixture runner.

use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, TransactionBehavior, params};
use sha2::{Digest, Sha256};

use crate::artifact::ArtifactId;
use crate::workflow::StepId;
pub mod history;

#[derive(Debug)]
pub enum JournalError {
    Sql(rusqlite::Error),
    Io(io::Error),
    WriterActive,
    UnsupportedSchema(i64),
    WalUnavailable,
    InvalidTransition,
    InvalidRecord,
}

impl fmt::Display for JournalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sql(error) => error.fmt(formatter),
            Self::Io(error) => error.fmt(formatter),
            Self::WriterActive => formatter.write_str("a journal writer is already active"),
            Self::UnsupportedSchema(version) => {
                write!(formatter, "unsupported journal schema {version}")
            }
            Self::WalUnavailable => formatter.write_str("SQLite WAL mode is unavailable"),
            Self::InvalidRecord => formatter.write_str("journal contains an invalid run record"),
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

pub struct RunJournal {
    connection: Connection,
    _writer_lock: File,
}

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
        let writer_lock = lock_writer(path)?;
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
            1..=3 => {}
            other => return Err(JournalError::UnsupportedSchema(other)),
        }
        if version < 2 {
            transaction.execute_batch(
                "ALTER TABLE runs ADD COLUMN failure_reason TEXT;
                 ALTER TABLE run_events ADD COLUMN failure_reason TEXT;
                 PRAGMA user_version = 2;",
            )?;
        }
        if version < 3 {
            transaction.execute_batch(
                "CREATE TABLE step_attempts (
                    id INTEGER PRIMARY KEY,
                    run_id INTEGER NOT NULL REFERENCES runs(id),
                    step_id TEXT NOT NULL,
                    tool TEXT NOT NULL,
                    state TEXT NOT NULL CHECK(state IN ('running', 'succeeded', 'failed', 'interrupted')),
                    UNIQUE(run_id, step_id)
                ) STRICT;
                CREATE UNIQUE INDEX one_active_step ON step_attempts(run_id) WHERE state = 'running';
                PRAGMA user_version = 3;",
            )?;
        }
        transaction.commit()?;
        Ok(Self {
            connection,
            _writer_lock: writer_lock,
        })
    }

    pub fn recover_interrupted(&mut self) -> Result<usize, JournalError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute(
            "INSERT INTO run_events(run_id, sequence, state, failure_reason)
             SELECT id, 2, 'failed', 'interrupted' FROM runs WHERE state = 'running'",
            [],
        )?;
        transaction.execute(
            "UPDATE step_attempts SET state = 'interrupted'
             WHERE state = 'running' AND run_id IN (SELECT id FROM runs WHERE state = 'running')",
            [],
        )?;
        let count = transaction.execute(
            "UPDATE runs SET state = 'failed', failure_reason = 'interrupted'
             WHERE state = 'running'",
            [],
        )?;
        transaction.commit()?;
        Ok(count)
    }

    pub fn begin(
        &mut self,
        workflow_id: &str,
        workflow: &[u8],
    ) -> Result<RunningRun<'_>, JournalError> {
        let digest = Sha256::digest(workflow);
        let transaction = self.connection.transaction()?;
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

pub enum StepOutcome {
    Succeeded,
    Failed,
}

#[must_use]
pub struct StepAttempt<'run> {
    connection: &'run mut Connection,
    id: i64,
}

impl RunningRun<'_> {
    pub fn begin_step(
        &mut self,
        step: &StepId,
        tool: &str,
    ) -> Result<StepAttempt<'_>, JournalError> {
        let connection = &mut self.journal.connection;
        let changed = connection.execute(
            "INSERT INTO step_attempts(run_id, step_id, tool, state)
             SELECT id, ?2, ?3, 'running' FROM runs WHERE id = ?1 AND state = 'running'",
            params![self.id, step.as_str(), tool],
        )?;
        if changed != 1 {
            return Err(JournalError::InvalidTransition);
        }
        let id = connection.last_insert_rowid();
        Ok(StepAttempt { connection, id })
    }

    pub fn finish(self, outcome: RunOutcome) -> Result<i64, JournalError> {
        let (state, artifact) = match outcome {
            RunOutcome::Succeeded(id) => ("succeeded", Some(id.to_string())),
            RunOutcome::Failed => ("failed", None),
        };
        let transaction = self.journal.connection.transaction()?;
        let values = params![self.id, state, artifact];
        let changed = transaction.execute(
            "UPDATE runs SET state = ?2, artifact_id = ?3
             WHERE id = ?1 AND state = 'running'
               AND NOT EXISTS (
                   SELECT 1 FROM step_attempts WHERE run_id = ?1
                     AND (state = 'running' OR (?2 = 'succeeded' AND state != 'succeeded'))
               )",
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

impl StepAttempt<'_> {
    pub fn finish(self, outcome: StepOutcome) -> Result<(), JournalError> {
        let state = match outcome {
            StepOutcome::Succeeded => "succeeded",
            StepOutcome::Failed => "failed",
        };
        let changed = self.connection.execute(
            "UPDATE step_attempts SET state = ?2
             WHERE id = ?1 AND state = 'running'
               AND run_id IN (SELECT id FROM runs WHERE state = 'running')",
            params![self.id, state],
        )?;
        if changed != 1 {
            return Err(JournalError::InvalidTransition);
        }
        Ok(())
    }
}

fn lock_writer(path: &Path) -> Result<File, JournalError> {
    let canonical = path.canonicalize().map_err(JournalError::Io)?;
    let mut name = canonical.into_os_string();
    name.push(".lock");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(name)
        .map_err(JournalError::Io)?;
    lock.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => JournalError::WriterActive,
        other => JournalError::Io(other.into()),
    })?;
    Ok(lock)
}
