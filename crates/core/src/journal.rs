//! Durable start and terminal observations for the local fixture runner.

use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use sha2::{Digest, Sha256};

use crate::artifact::ArtifactId;
use crate::workflow::{MAX_WORKFLOW_TIMEOUT, StepId};
use leases::RunLease;
pub mod backup;
pub mod history;
pub mod imports;
mod leases;
pub mod library;
pub mod queue;
pub mod task_retention;
pub mod task_runs;
pub mod task_schedules;
pub mod task_watch;

const SCHEMA_VERSION: i64 = task_runs::due::VERSION;
const BUSY_TIMEOUT: Duration = Duration::from_millis(250);

#[derive(Debug)]
pub enum JournalError {
    Sql(rusqlite::Error),
    Io(io::Error),
    WriterActive,
    UnsupportedSchema(i64),
    WalUnavailable,
    InvalidTransition,
    LeaseExpired,
    InvalidRecord,
}

impl JournalError {
    pub fn is_storage_exhausted(&self) -> bool {
        match self {
            Self::Sql(error) => error.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull),
            Self::Io(error) => matches!(
                error.kind(),
                io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
            ),
            _ => false,
        }
    }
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
            Self::LeaseExpired => formatter.write_str("workflow worker lease expired"),
        }
    }
}

impl std::error::Error for JournalError {}

impl From<io::Error> for JournalError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<rusqlite::Error> for JournalError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

pub struct RunJournal {
    connection: Connection,
    writer_lock: Arc<File>,
}

#[must_use]
pub struct RunningRun<'journal> {
    journal: &'journal mut RunJournal,
    lease: RunLease,
}

pub enum RunOutcome {
    Succeeded(ArtifactId),
    DemoRevisionChanged,
    Failed,
}

#[derive(Debug, Eq, PartialEq)]
pub enum RunCompletion {
    Recorded(i64),
    Cancelled(i64),
    Interrupted(i64),
}

#[derive(Debug, Eq, PartialEq)]
pub enum CancellationRequest {
    Accepted,
    NotRunning,
}

/// Request cancellation without taking ownership of the executing run.
pub fn request_cancellation(path: &Path, id: i64) -> Result<CancellationRequest, JournalError> {
    let mut connection = open_control(path)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if !(4..=SCHEMA_VERSION).contains(&version) {
        return Err(JournalError::UnsupportedSchema(version));
    }
    let changed = transaction.execute(
        "UPDATE runs SET cancel_requested = 1
         WHERE id = ?1 AND state = 'running' AND cancel_requested = 0",
        [id],
    )?;
    let accepted = if changed == 1 {
        append_event(&transaction, id, "cancel_requested", None, None)?;
        true
    } else {
        transaction.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM runs WHERE id = ?1 AND state = 'running' AND cancel_requested = 1
             )",
            [id],
            |row| row.get::<_, bool>(0),
        )?
    };
    transaction.commit()?;
    Ok(if accepted {
        CancellationRequest::Accepted
    } else {
        CancellationRequest::NotRunning
    })
}

impl RunJournal {
    pub fn open(path: &Path) -> Result<Self, JournalError> {
        let mut connection = Connection::open_with_flags(
            path,
            OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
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
            1..=SCHEMA_VERSION => {}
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
        if version < 4 {
            transaction.execute_batch(
                "ALTER TABLE runs ADD COLUMN cancel_requested INTEGER NOT NULL DEFAULT 0
                 CHECK(cancel_requested IN (0, 1));
                 PRAGMA user_version = 4;",
            )?;
        }
        if version < 5 {
            transaction.execute_batch(
                "CREATE TABLE demo_jobs (
                    run_id INTEGER PRIMARY KEY REFERENCES runs(id),
                    request_key TEXT NOT NULL UNIQUE,
                    claimed INTEGER NOT NULL DEFAULT 0 CHECK(claimed IN (0, 1))
                 ) STRICT;
                 CREATE INDEX pending_demo_jobs ON demo_jobs(run_id) WHERE claimed = 0;
                 PRAGMA user_version = 5;",
            )?;
        }
        if version < imports::VERSION {
            transaction.execute_batch(imports::MIGRATION)?;
            transaction.pragma_update(None, "user_version", imports::VERSION)?;
        }
        if version < leases::VERSION {
            transaction.execute_batch(leases::MIGRATION)?;
            transaction.pragma_update(None, "user_version", leases::VERSION)?;
        }
        if version < queue::RETRY_VERSION {
            transaction.execute_batch(queue::RETRY_MIGRATION)?;
            transaction.pragma_update(None, "user_version", queue::RETRY_VERSION)?;
        }
        if version < imports::MEMORY_VERSION {
            transaction.execute_batch(imports::MEMORY_MIGRATION)?;
            transaction.pragma_update(None, "user_version", imports::MEMORY_VERSION)?;
        }
        if version < library::VERSION {
            transaction.execute_batch(library::MIGRATION)?;
            transaction.pragma_update(None, "user_version", library::VERSION)?;
        }
        if version < task_runs::VERSION {
            transaction.execute_batch(task_runs::MIGRATION)?;
            transaction.pragma_update(None, "user_version", task_runs::VERSION)?;
        }
        if version < task_schedules::VERSION {
            transaction.execute_batch(task_schedules::MIGRATION)?;
            transaction.pragma_update(None, "user_version", task_schedules::VERSION)?;
        }
        if version < library::LINEAGE_VERSION {
            transaction.execute_batch(library::LINEAGE_MIGRATION)?;
            transaction.pragma_update(None, "user_version", library::LINEAGE_VERSION)?;
        }
        if version < task_watch::VERSION {
            transaction.execute_batch(task_watch::MIGRATION)?;
            transaction.pragma_update(None, "user_version", task_watch::VERSION)?;
        }
        if version < task_retention::VERSION {
            transaction.execute_batch(task_retention::MIGRATION)?;
            transaction.pragma_update(None, "user_version", task_retention::VERSION)?;
        }
        if version < task_runs::today::VERSION {
            transaction.execute_batch(task_runs::today::MIGRATION)?;
            transaction.pragma_update(None, "user_version", task_runs::today::VERSION)?;
        }
        if version < task_runs::due::VERSION {
            transaction.execute_batch(task_runs::due::MIGRATION)?;
            transaction.pragma_update(None, "user_version", task_runs::due::VERSION)?;
        }
        transaction.commit()?;
        Ok(Self {
            connection,
            writer_lock: Arc::new(writer_lock),
        })
    }

    pub fn open_with_imports(path: &Path) -> Result<(Self, imports::ImportJournal), JournalError> {
        let journal = Self::open(path)?;
        let imports = imports::ImportJournal::recover(path, journal.writer_lock.clone())?;
        Ok((journal, imports))
    }

    pub fn recover_interrupted(&mut self) -> Result<usize, JournalError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute(
            "INSERT INTO run_events(run_id, sequence, state, failure_reason)
             SELECT id, (SELECT MAX(sequence) + 1 FROM run_events WHERE run_id = runs.id), 'failed',
                    CASE cancel_requested WHEN 1 THEN 'cancelled' ELSE 'interrupted' END
             FROM runs WHERE state = 'running'
               AND id NOT IN (SELECT run_id FROM demo_jobs WHERE claimed = 0)",
            [],
        )?;
        transaction.execute(
            "UPDATE step_attempts SET state = 'interrupted'
             WHERE state = 'running' AND run_id IN (SELECT id FROM runs WHERE state = 'running')",
            [],
        )?;
        let count = transaction.execute(
            "UPDATE runs SET state = 'failed',
                    failure_reason = CASE cancel_requested WHEN 1 THEN 'cancelled' ELSE 'interrupted' END
             WHERE state = 'running'
               AND id NOT IN (SELECT run_id FROM demo_jobs WHERE claimed = 0)",
            [],
        )?;
        transaction.execute("UPDATE run_leases SET active = 0 WHERE active = 1", [])?;
        transaction.commit()?;
        Ok(count)
    }

    pub fn begin(
        &mut self,
        workflow_id: &str,
        workflow: &[u8],
    ) -> Result<RunningRun<'_>, JournalError> {
        self.begin_with_timeout(workflow_id, workflow, MAX_WORKFLOW_TIMEOUT)
    }

    /// Start a recorded run with a lease bounded by the validated workflow timeout.
    pub fn begin_with_timeout(
        &mut self,
        workflow_id: &str,
        workflow: &[u8],
        timeout: NonZeroU32,
    ) -> Result<RunningRun<'_>, JournalError> {
        let digest = Sha256::digest(workflow);
        let transaction = self.connection.transaction()?;
        let id = insert_run(&transaction, workflow_id, &digest[..], "running")?;
        let lease = RunLease::claim(&transaction, id, timeout)?;
        transaction.commit()?;
        Ok(RunningRun {
            journal: self,
            lease,
        })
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
    lease: RunLease,
}

impl RunningRun<'_> {
    /// Use this deadline for worker operations under this run's lease.
    pub fn deadline(&self) -> Instant {
        self.lease.deadline
    }

    pub fn cancellation_requested(&self) -> Result<bool, JournalError> {
        self.lease.observe(&self.journal.connection)?.live()
    }

    pub fn begin_step(
        &mut self,
        step: &StepId,
        tool: &str,
    ) -> Result<StepAttempt<'_>, JournalError> {
        let connection = &mut self.journal.connection;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        self.lease.observe(&transaction)?.live()?;
        let changed = transaction.execute(
            "INSERT INTO step_attempts(run_id, step_id, tool, state)
             SELECT id, ?2, ?3, 'running' FROM runs
             WHERE id = ?1 AND state = 'running' AND cancel_requested = 0",
            params![self.lease.run_id, step.as_str(), tool],
        )?;
        if changed != 1 {
            return Err(JournalError::InvalidTransition);
        }
        let id = transaction.last_insert_rowid();
        transaction.commit()?;
        Ok(StepAttempt {
            connection,
            id,
            lease: self.lease,
        })
    }

    pub fn finish(self, outcome: RunOutcome) -> Result<RunCompletion, JournalError> {
        let transaction = self
            .journal
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = self.lease.run_id;
        let control = self.lease.observe(&transaction)?;
        if control.expired {
            transaction.execute(
                "UPDATE step_attempts SET state = 'interrupted' WHERE run_id = ?1 AND state = 'running'",
                [id],
            )?;
        }
        let (state, artifact, reason, completion) =
            match (control.cancelled, control.expired, outcome) {
                (true, _, _) => (
                    "failed",
                    None,
                    Some("cancelled"),
                    RunCompletion::Cancelled(id),
                ),
                (false, true, _) => (
                    "failed",
                    None,
                    Some("lease_expired"),
                    RunCompletion::Interrupted(id),
                ),
                (false, false, RunOutcome::Succeeded(artifact)) => (
                    "succeeded",
                    Some(artifact.to_string()),
                    None,
                    RunCompletion::Recorded(id),
                ),
                (false, false, RunOutcome::DemoRevisionChanged) => (
                    "failed",
                    None,
                    Some("demo_revision_changed"),
                    RunCompletion::Recorded(id),
                ),
                (false, false, RunOutcome::Failed) => {
                    ("failed", None, None, RunCompletion::Recorded(id))
                }
            };
        let changed = transaction.execute(
            "UPDATE runs SET state = ?2, artifact_id = ?3, failure_reason = ?4
             WHERE id = ?1 AND state = 'running'
               AND NOT EXISTS (
                   SELECT 1 FROM step_attempts WHERE run_id = ?1
                     AND (state = 'running' OR (?2 = 'succeeded' AND state != 'succeeded'))
               )",
            params![id, state, artifact, reason],
        )?;
        if changed != 1 {
            return Err(JournalError::InvalidTransition);
        }
        append_event(&transaction, id, state, artifact.as_deref(), reason)?;
        self.lease.retire(&transaction)?;
        transaction.commit()?;
        Ok(completion)
    }
}

impl StepAttempt<'_> {
    pub fn cancellation_requested(&self) -> Result<bool, JournalError> {
        self.lease.observe(self.connection)?.live()
    }

    pub fn finish(self, outcome: StepOutcome) -> Result<(), JournalError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let state = match (self.lease.observe(&transaction)?.live()?, outcome) {
            (true, _) => "interrupted",
            (false, StepOutcome::Succeeded) => "succeeded",
            (false, StepOutcome::Failed) => "failed",
        };
        let changed = transaction.execute(
            "UPDATE step_attempts SET state = ?2 WHERE id = ?1 AND state = 'running' AND run_id = ?3",
            params![self.id, state, self.lease.run_id],
        )?;
        if changed != 1 {
            return Err(JournalError::InvalidTransition);
        }
        transaction.commit()?;
        Ok(())
    }
}

fn open_control(path: &Path) -> Result<Connection, JournalError> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    connection.pragma_update(None, "synchronous", "FULL")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    Ok(connection)
}

fn insert_run(
    transaction: &rusqlite::Transaction<'_>,
    workflow_id: &str,
    digest: &[u8],
    first_event: &str,
) -> Result<i64, JournalError> {
    transaction.execute(
        "INSERT INTO runs(workflow_id, workflow_digest, state) VALUES (?1, ?2, 'running')",
        params![workflow_id, digest],
    )?;
    let id = transaction.last_insert_rowid();
    append_event(transaction, id, first_event, None, None)?;
    Ok(id)
}

fn append_event(
    transaction: &rusqlite::Transaction<'_>,
    id: i64,
    state: &str,
    artifact: Option<&str>,
    reason: Option<&str>,
) -> Result<(), JournalError> {
    transaction.execute(
        "INSERT INTO run_events(run_id, sequence, state, artifact_id, failure_reason)
         SELECT ?1, COALESCE(MAX(sequence), 0) + 1, ?2, ?3, ?4
         FROM run_events WHERE run_id = ?1",
        params![id, state, artifact, reason],
    )?;
    Ok(())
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
