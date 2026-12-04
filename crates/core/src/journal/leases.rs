//! Persisted ownership and deadlines for journaled workflow runs.

use std::io;
use std::num::NonZeroU32;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::workflow::MAX_WORKFLOW_TIMEOUT;

use super::JournalError;

pub(super) const VERSION: i64 = 7;
pub(super) const MIGRATION: &str = "CREATE TABLE run_leases (
    generation INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id INTEGER NOT NULL REFERENCES runs(id),
    expires_at_ms INTEGER NOT NULL CHECK(expires_at_ms >= 0),
    active INTEGER NOT NULL DEFAULT 1 CHECK(active IN (0, 1))
) STRICT;
CREATE UNIQUE INDEX one_active_run_lease ON run_leases(run_id) WHERE active = 1;";

#[derive(Clone, Copy)]
pub(super) struct RunLease {
    pub(super) run_id: i64,
    pub(super) deadline: Instant,
    generation: i64,
}

pub(super) struct RunControl {
    pub(super) cancelled: bool,
    pub(super) expired: bool,
}

impl RunLease {
    pub(super) fn claim(
        transaction: &Transaction<'_>,
        run_id: i64,
        timeout: NonZeroU32,
    ) -> Result<Self, JournalError> {
        if timeout > MAX_WORKFLOW_TIMEOUT {
            return Err(JournalError::InvalidTransition);
        }
        let deadline = Instant::now() + Duration::from_secs(u64::from(timeout.get()));
        let expires_at = unix_millis()?
            .checked_add(i64::from(timeout.get()) * 1_000)
            .ok_or(JournalError::InvalidRecord)?;
        let generation = transaction.query_row(
            "INSERT INTO run_leases(run_id, expires_at_ms) VALUES (?1, ?2) RETURNING generation",
            params![run_id, expires_at],
            |row| row.get(0),
        )?;
        Ok(Self {
            run_id,
            deadline,
            generation,
        })
    }

    pub(super) fn observe(self, connection: &Connection) -> Result<RunControl, JournalError> {
        let (expires_at, cancelled): (i64, bool) = connection.query_row(
            "SELECT run_leases.expires_at_ms, runs.cancel_requested FROM run_leases
             JOIN runs ON runs.id = run_leases.run_id
             WHERE run_leases.run_id = ?1 AND generation = ?2 AND active = 1 AND runs.state = 'running'",
            params![self.run_id, self.generation],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()?.ok_or(JournalError::InvalidTransition)?;
        Ok(RunControl {
            cancelled,
            expired: Instant::now() >= self.deadline || unix_millis()? >= expires_at,
        })
    }

    pub(super) fn retire(self, transaction: &Transaction<'_>) -> Result<(), JournalError> {
        let changed = transaction.execute(
            "UPDATE run_leases SET active = 0 WHERE run_id = ?1 AND generation = ?2 AND active = 1",
            params![self.run_id, self.generation],
        )?;
        if changed != 1 {
            return Err(JournalError::InvalidTransition);
        }
        Ok(())
    }
}

impl RunControl {
    pub(super) fn live(self) -> Result<bool, JournalError> {
        if self.expired {
            return Err(JournalError::LeaseExpired);
        }
        Ok(self.cancelled)
    }
}

fn unix_millis() -> Result<i64, JournalError> {
    let since_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    i64::try_from(since_epoch.as_millis()).map_err(|_| JournalError::InvalidRecord)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::RunJournal;

    #[test]
    fn elapsed_monotonic_deadline_expires_a_lease_with_wall_time_remaining() {
        let root = tempfile::tempdir().unwrap();
        let mut journal = RunJournal::open(&root.path().join("runs.sqlite3")).unwrap();
        let mut run = journal.begin("fixture", b"workflow").unwrap();
        run.lease.deadline = Instant::now();
        assert!(matches!(
            run.cancellation_requested(),
            Err(JournalError::LeaseExpired)
        ));
    }
}
