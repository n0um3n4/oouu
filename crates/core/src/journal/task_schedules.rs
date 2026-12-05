//! Admit each scheduled occurrence once and record why a repeat was skipped.

use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::Serialize;

use super::library::{Library, LibraryError, read_item};
use super::task_runs::{enqueue, event};
use super::{JournalError, open_control};
use crate::schedule::ScheduleRule;

pub(super) const VERSION: i64 = 12;
pub(super) const MIGRATION: &str = "
    CREATE TABLE IF NOT EXISTS task_schedules (
        task_id INTEGER PRIMARY KEY REFERENCES task_library(id),
        revision INTEGER NOT NULL REFERENCES task_revisions(id),
        rule TEXT NOT NULL,
        next_at INTEGER
    ) STRICT;
    CREATE INDEX IF NOT EXISTS task_schedule_due ON task_schedules(next_at) WHERE next_at IS NOT NULL;";

#[derive(Debug, Serialize)]
pub struct SavedSchedule {
    pub rule: ScheduleRule,
    pub revision: i64,
    pub next_at: Option<i64>,
}

impl Library {
    pub fn task_schedule(&self, id: i64) -> Result<Option<SavedSchedule>, LibraryError> {
        let connection = open_control(&self.path)?;
        let data = connection
            .query_row(
                "SELECT revision, rule, next_at FROM task_schedules WHERE task_id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get::<_, String>(1)?, row.get(2)?)),
            )
            .optional()?;
        data.map(|(revision, rule, next_at)| {
            Ok(SavedSchedule {
                rule: decode(&rule)?,
                revision,
                next_at,
            })
        })
        .transpose()
    }

    pub fn set_task_schedule(
        &self,
        id: i64,
        revision: i64,
        rule: &ScheduleRule,
        now: i64,
    ) -> Result<[i64; 3], LibraryError> {
        let next = rule
            .checked()
            .map_err(|error| LibraryError::Invalid(error.into()))?
            .next_three(now)
            .ok_or_else(|| LibraryError::Invalid("Choose another repeat time.".into()))?;
        let encoded = serde_json::to_string(rule).map_err(|_| JournalError::InvalidRecord)?;
        let mut connection = open_control(&self.path)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let item = read_item(&write, id)?;
        if item.template || item.archived || item.revision != revision {
            return Err(LibraryError::Conflict);
        }
        write.execute("INSERT INTO task_schedules(task_id, revision, rule, next_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(task_id) DO UPDATE SET revision = excluded.revision, rule = excluded.rule, next_at = excluded.next_at",
            params![id, revision, encoded, next[0]])?;
        write.commit()?;
        Ok(next)
    }

    pub fn pause_task_schedule(&self, id: i64) -> Result<(), LibraryError> {
        let changed = open_control(&self.path)?.execute(
            "UPDATE task_schedules SET next_at = NULL WHERE task_id = ?1",
            [id],
        )?;
        if changed == 0 {
            return Err(LibraryError::Missing);
        }
        Ok(())
    }

    pub fn resume_task_schedule(&self, id: i64, now: i64) -> Result<i64, LibraryError> {
        let mut connection = open_control(&self.path)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let item = read_item(&write, id)?;
        if item.archived {
            return Err(LibraryError::Conflict);
        }
        let (encoded, current) = write
            .query_row(
                "SELECT rule, next_at FROM task_schedules WHERE task_id = ?1",
                [id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?)),
            )
            .optional()?
            .ok_or(LibraryError::Missing)?;
        if let Some(current) = current {
            return Ok(current);
        }
        let next = decode(&encoded)?
            .checked()
            .ok()
            .and_then(|rule| rule.next_after(now))
            .ok_or(JournalError::InvalidRecord)?;
        write.execute(
            "UPDATE task_schedules SET next_at = ?2 WHERE task_id = ?1",
            params![id, next],
        )?;
        write.commit()?;
        Ok(next)
    }

    pub fn admit_scheduled(&self, now: i64) -> Result<bool, LibraryError> {
        let mut connection = open_control(&self.path)?;
        let ready = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM task_schedules JOIN task_library ON task_id = task_library.id
             WHERE next_at <= ?1 AND archived = 0)",
            [now],
            |row| row.get::<_, bool>(0),
        )?;
        if !ready {
            return Ok(false);
        }
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let row = write.query_row(
            "SELECT task_id, revision, next_at, rule FROM task_schedules JOIN task_library ON task_id = task_library.id
             WHERE next_at <= ?1 AND archived = 0 ORDER BY next_at, task_id LIMIT 1",
            [now], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?, row.get::<_, String>(3)?)),
        ).optional()?;
        let Some((id, revision, first, rule)) = row else {
            return Ok(false);
        };
        let due = decode(&rule)?
            .checked()
            .ok()
            .and_then(|rule| rule.due(first, now))
            .ok_or(JournalError::InvalidRecord)?;
        let exists = write.query_row(
            "SELECT EXISTS(SELECT 1 FROM task_runs WHERE task_id = ?1 AND scheduled = ?2
                UNION SELECT 1 FROM task_tombstones WHERE task_id = ?1 AND scheduled = ?2)",
            params![id, due.latest],
            |row| row.get::<_, bool>(0),
        )?;
        if !exists {
            let run = match enqueue(&write, id, revision, Some(due.latest), None, now) {
                Ok(run) => run,
                Err(LibraryError::Conflict) => {
                    write.execute(
                        "INSERT INTO task_runs(task_id, revision, scheduled, created, state) VALUES (?1, ?2, ?3, ?4, 'skipped')",
                        params![id, revision, due.latest, now],
                    )?;
                    let run = write.last_insert_rowid();
                    event(
                        &write,
                        run,
                        now,
                        "Skipped this repeat because an earlier run still needs attention.",
                    )?;
                    run
                }
                Err(LibraryError::Full) => return Ok(false),
                Err(error) => return Err(error),
            };
            if let Some(first) = due.missed_since {
                let timestamp =
                    jiff::Timestamp::from_second(first).map_err(|_| JournalError::InvalidRecord)?;
                let date = jiff::tz::TimeZone::UTC.to_datetime(timestamp).date();
                event(
                    &write,
                    run,
                    now,
                    &format!(
                        "Earlier repeats since {date} were missed while oouu was unavailable."
                    ),
                )?;
            }
        }
        write.execute(
            "UPDATE task_schedules SET next_at = ?2 WHERE task_id = ?1",
            params![id, due.next],
        )?;
        write.commit()?;
        Ok(true)
    }
}

fn decode(value: &str) -> Result<ScheduleRule, LibraryError> {
    serde_json::from_str(value).map_err(|_| JournalError::InvalidRecord.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artifact::ArtifactStore;
    use crate::journal::{RunJournal, library::Definition, queue::RequestKey};
    use crate::schedule::Repeat;

    #[test]
    fn idle_dispatchers_return_while_another_connection_is_writing() {
        let root = tempfile::tempdir().unwrap();
        let database = root.path().join("runs.sqlite3");
        let mut journal = RunJournal::open(&database).unwrap();
        let library = Library::new(&database);
        let artifacts = ArtifactStore::open(root.path()).unwrap();
        let snapshots = ArtifactStore::open_snapshots(root.path()).unwrap();
        let mut writer = open_control(&database).unwrap();
        let writing = writer
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();

        assert!(journal.dispatch_next_demo(&artifacts).unwrap().is_none());
        assert!(library.claim_run(&snapshots, 0).unwrap().is_none());
        assert!(!library.admit_scheduled(0).unwrap());

        writing.rollback().unwrap();
    }

    #[test]
    fn catches_up_once_with_pinned_revision_and_skips_overlap() {
        let root = tempfile::tempdir().unwrap();
        let database = root.path().join("runs.sqlite3");
        let owner = RunJournal::open(&database).unwrap();
        let library = Library::new(&database);
        let definition = Definition {
            title: "Weekly sales".into(),
            tags: vec!["Sales".into()],
            description: "".into(),
            source: include_str!("../../../../examples/oouu/sales-to-email.oouu").into(),
        };
        let task = library.create(definition.clone(), false).unwrap();
        let rule = ScheduleRule {
            repeat: Repeat::Daily,
            time: "08:00".into(),
            zone: "UTC".into(),
        };
        let [first, second, third] = library
            .set_task_schedule(task.id, task.revision, &rule, 0)
            .unwrap();
        let current = library.update(task.id, task.revision, definition).unwrap();
        assert_ne!(current.revision, task.revision);
        drop(owner);
        let _owner = RunJournal::open(&database).unwrap();
        assert!(library.admit_scheduled(second + 2).unwrap());
        assert!(!library.admit_scheduled(second + 2).unwrap());
        let records = library.recent_runs(i64::MAX).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].scheduled, Some(second));
        assert_eq!(records[0].revision, task.revision);
        assert!(library.admit_scheduled(third).unwrap());
        assert_eq!(library.recent_runs(i64::MAX).unwrap()[0].state, "skipped");
        library.pause_task_schedule(task.id).unwrap();
        assert!(
            library
                .task_schedule(task.id)
                .unwrap()
                .unwrap()
                .next_at
                .is_none()
        );
        let after_pause = library.resume_task_schedule(task.id, third + 10).unwrap();
        assert!(after_pause > third);
        assert!(first < second);
        assert!(matches!(
            library.start_run(
                task.id,
                &RequestKey::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap(),
                third + 10
            ),
            Err(LibraryError::Conflict)
        ));
    }
}
