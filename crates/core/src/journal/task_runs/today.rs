//! A bounded review list derived from saved tasks and their durable runs.

use rusqlite::{TransactionBehavior, params};
use serde::Serialize;

use crate::journal::library::{Library, LibraryError};
use crate::journal::open_control;

use super::{
    RUNS, TaskRun,
    due::{DatedItem, open_dates},
    event, get_run, read_run,
};

pub(in crate::journal) const VERSION: i64 = 16;
pub(in crate::journal) const MIGRATION: &str = "
    CREATE TABLE IF NOT EXISTS task_reviews (
        run_id INTEGER PRIMARY KEY REFERENCES task_runs(id) ON DELETE CASCADE,
        reviewed_at INTEGER NOT NULL
    ) STRICT;";

const REVIEW_STATES: &str = "('finished','failed','interrupted')";

#[derive(Debug, Serialize)]
pub struct Upcoming {
    pub task_id: i64,
    pub title: String,
    pub next_at: i64,
}

#[derive(Debug, Serialize)]
pub struct Today {
    pub dates: Vec<DatedItem>,
    pub waiting: Vec<TaskRun>,
    pub upcoming: Vec<Upcoming>,
    pub review: Vec<TaskRun>,
}

impl Library {
    pub fn today(&self) -> Result<Today, LibraryError> {
        let mut connection = open_control(&self.path)?;
        let read = connection.transaction()?;
        let open_tasks = "JOIN task_library t ON t.id = task_runs.task_id WHERE t.archived = 0";
        let mut waiting = read.prepare(&format!(
            "{RUNS} {open_tasks} AND state = 'waiting' ORDER BY task_runs.id LIMIT 16"
        ))?;
        let waiting = waiting
            .query_map([], read_run)?
            .collect::<rusqlite::Result<_>>()?;
        let mut review = read.prepare(&format!(
            "{RUNS} {open_tasks} AND state IN {REVIEW_STATES}
             AND NOT EXISTS (SELECT 1 FROM task_reviews WHERE run_id = task_runs.id)
             ORDER BY task_runs.id DESC LIMIT 50"
        ))?;
        let review = review
            .query_map([], read_run)?
            .collect::<rusqlite::Result<_>>()?;
        let mut upcoming = read.prepare(
            "SELECT s.task_id, r.title, s.next_at
             FROM task_schedules s JOIN task_library t ON t.id = s.task_id
             JOIN task_revisions r ON r.id = s.revision
             WHERE t.archived = 0 AND s.next_at IS NOT NULL
             ORDER BY s.next_at, s.task_id LIMIT 50",
        )?;
        let upcoming = upcoming
            .query_map([], |row| {
                Ok(Upcoming {
                    task_id: row.get(0)?,
                    title: row.get(1)?,
                    next_at: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Today {
            dates: open_dates(&read)?,
            waiting,
            review,
            upcoming,
        })
    }

    pub fn mark_reviewed(&self, id: i64, now: i64) -> Result<(), LibraryError> {
        let mut connection = open_control(&self.path)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let run = get_run(&write, id)?;
        if !matches!(run.state.as_str(), "finished" | "failed" | "interrupted") {
            return Err(LibraryError::Invalid(
                "Wait until this run has ended to mark it reviewed.".into(),
            ));
        }
        let inserted = write.execute(
            "INSERT INTO task_reviews(run_id, reviewed_at) VALUES(?1, ?2) ON CONFLICT DO NOTHING",
            params![id, now],
        )?;
        if inserted != 0 {
            event(&write, id, now, "You marked this run as reviewed.")?;
        }
        write.commit()?;
        Ok(())
    }
}
