use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;

use crate::journal::{
    library::{Library, LibraryError},
    open_control,
};
use crate::oouu::DueDate;

use super::event;

pub(in crate::journal) const VERSION: i64 = 17;
pub(in crate::journal) const MIGRATION: &str = "
    CREATE TABLE IF NOT EXISTS task_dates (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        run_id INTEGER NOT NULL REFERENCES task_runs(id) ON DELETE CASCADE,
        label TEXT NOT NULL,
        due_day TEXT NOT NULL,
        done INTEGER NOT NULL CHECK(done IN (0,1)),
        UNIQUE(run_id, label, due_day)
    ) STRICT;
    CREATE INDEX IF NOT EXISTS finished_run_revision
        ON task_runs(task_id, revision, id DESC) WHERE state = 'finished';";

#[derive(Debug, Serialize)]
pub struct DatedItem {
    pub id: i64,
    pub run_id: i64,
    pub task_id: i64,
    pub label: String,
    pub on: String,
}

pub(super) fn store_dates(
    connection: &Connection,
    run: i64,
    dates: &[DueDate],
) -> Result<(), LibraryError> {
    let mut statement = connection.prepare_cached(
        "INSERT INTO task_dates(run_id, label, due_day, done)
         SELECT ?1, ?2, ?3, EXISTS (
            SELECT 1 FROM task_dates d JOIN task_runs prior ON prior.id = d.run_id
            WHERE prior.task_id = current.task_id AND prior.revision = current.revision
              AND d.label = ?2 AND d.due_day = ?3 AND d.done = 1
         ) FROM task_runs current WHERE current.id = ?1 ON CONFLICT DO NOTHING",
    )?;
    for date in dates {
        statement.execute(params![run, date.label, date.on])?;
    }
    Ok(())
}

pub(super) fn open_dates(connection: &Connection) -> Result<Vec<DatedItem>, LibraryError> {
    let mut statement = connection.prepare(
        "SELECT d.id, r.id, r.task_id, d.label, d.due_day
         FROM task_dates d JOIN task_runs r ON r.id = d.run_id
         JOIN task_library t ON t.id = r.task_id
         WHERE d.done = 0 AND t.archived = 0
           AND r.revision = (SELECT max(id) FROM task_revisions WHERE task_id = r.task_id)
           AND r.id = (SELECT max(id) FROM task_runs WHERE task_id = r.task_id
                       AND revision = r.revision AND state = 'finished')
         ORDER BY d.due_day, d.id LIMIT 50",
    )?;
    Ok(statement
        .query_map([], |row| {
            Ok(DatedItem {
                id: row.get(0)?,
                run_id: row.get(1)?,
                task_id: row.get(2)?,
                label: row.get(3)?,
                on: row.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

impl Library {
    pub fn mark_date_done(&self, id: i64, now: i64) -> Result<(), LibraryError> {
        let mut connection = open_control(&self.path)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (run, task, revision, label, day): (i64, i64, i64, String, String) = write
            .query_row(
                "SELECT r.id, r.task_id, r.revision, d.label, d.due_day
             FROM task_dates d JOIN task_runs r ON r.id = d.run_id WHERE d.id = ?1",
                [id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .optional()?
            .ok_or(LibraryError::Missing)?;
        let changed = write.execute(
            "UPDATE task_dates SET done = 1 WHERE done = 0 AND label = ?1 AND due_day = ?2
               AND run_id IN (SELECT id FROM task_runs WHERE task_id = ?3 AND revision = ?4)",
            params![label, day, task, revision],
        )?;
        if changed != 0 {
            event(&write, run, now, "You marked a date as done.")?;
        }
        write.commit()?;
        Ok(())
    }
}
