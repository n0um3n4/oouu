//! Remove completed activity without allowing its scheduled time to run twice.

use rusqlite::{OptionalExtension, TransactionBehavior, params};

use super::library::{Library, LibraryError};
use super::{JournalError, open_control};
use crate::artifact::{ArtifactId, ArtifactStore};

pub(super) const VERSION: i64 = 15;
pub(super) const MIGRATION: &str = "
    CREATE TABLE IF NOT EXISTS task_tombstones (
        run_id INTEGER PRIMARY KEY,
        task_id INTEGER NOT NULL REFERENCES task_library(id),
        scheduled INTEGER,
        request_key TEXT UNIQUE,
        UNIQUE(task_id, scheduled)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS removed_task_blobs (
        snapshot INTEGER NOT NULL CHECK(snapshot IN (0,1)),
        digest TEXT NOT NULL,
        PRIMARY KEY(snapshot, digest)
    ) STRICT;";

impl Library {
    pub fn delete_finished_run(&self, run: i64) -> Result<(), LibraryError> {
        let mut connection = open_control(&self.path)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let state = write
            .query_row("SELECT state FROM task_runs WHERE id = ?1", [run], |row| {
                row.get::<_, String>(0)
            })
            .optional()?
            .ok_or(LibraryError::Missing)?;
        if matches!(state.as_str(), "waiting" | "queued" | "running") {
            return Err(LibraryError::Conflict);
        }
        write.execute(
            "INSERT INTO task_tombstones SELECT id, task_id, scheduled, request_key
            FROM task_runs WHERE id = ?1",
            [run],
        )?;
        write.execute(
            "INSERT OR IGNORE INTO removed_task_blobs
            SELECT 0, result FROM task_runs WHERE id = ?1 AND result IS NOT NULL",
            [run],
        )?;
        write.execute(
            "INSERT OR IGNORE INTO removed_task_blobs
            SELECT 1, digest FROM task_run_files WHERE run_id = ?1",
            [run],
        )?;
        write.execute("DELETE FROM task_runs WHERE id = ?1", [run])?;
        write.commit()?;
        Ok(())
    }

    /// Call before task admission opens while the journal owner is held.
    pub fn collect_removed_task_blobs(
        &self,
        snapshots: &ArtifactStore,
        results: &ArtifactStore,
    ) -> Result<(), LibraryError> {
        let mut connection = open_control(&self.path)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let pending = write
            .prepare("SELECT snapshot, digest FROM removed_task_blobs LIMIT 256")?
            .query_map([], |row| {
                Ok((row.get::<_, bool>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (snapshot, digest) in pending {
            let referenced = if snapshot {
                write.query_row(
                    "SELECT EXISTS(
                    SELECT 1 FROM task_run_files WHERE digest = ?1
                    UNION SELECT 1 FROM task_saved_files WHERE digest = ?1)",
                    [&digest],
                    |row| row.get::<_, bool>(0),
                )?
            } else {
                write.query_row(
                    "SELECT EXISTS(
                    SELECT 1 FROM task_runs WHERE result = ?1
                    UNION SELECT 1 FROM runs WHERE artifact_id = ?1
                    UNION SELECT 1 FROM run_events WHERE artifact_id = ?1)",
                    [&digest],
                    |row| row.get::<_, bool>(0),
                )?
            };
            if !referenced {
                let store = if snapshot { snapshots } else { results };
                let id = digest.parse::<ArtifactId>().map_err(JournalError::from)?;
                store.remove(id).map_err(JournalError::from)?;
            }
            write.execute(
                "DELETE FROM removed_task_blobs WHERE snapshot = ?1 AND digest = ?2",
                params![snapshot, digest],
            )?;
        }
        write.commit()?;
        Ok(())
    }
}
