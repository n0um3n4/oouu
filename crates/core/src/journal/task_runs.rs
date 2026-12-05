//! Durable execution records for saved tasks.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde::Serialize;

use super::library::{Library, LibraryError, read_item};
use super::queue::RequestKey;
use super::{JournalError, open_control};
use crate::artifact::{ArtifactId, ArtifactStore};
use crate::oouu::{Admitted, Compiled, DueDate, RunOutput};

pub(super) mod due;
mod files;
pub(super) mod today;
pub use files::FileSelection;

pub(super) const VERSION: i64 = 11;
pub(super) const MIGRATION: &str = "
    CREATE TABLE IF NOT EXISTS task_runs (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        task_id INTEGER NOT NULL REFERENCES task_library(id),
        revision INTEGER NOT NULL REFERENCES task_revisions(id),
        created INTEGER NOT NULL,
        scheduled INTEGER,
        request_key TEXT UNIQUE,
        state TEXT NOT NULL CHECK(state IN (
            'waiting','queued','running','finished','failed','cancelled','interrupted','skipped')),
        result TEXT,
        UNIQUE(task_id, scheduled),
        CHECK((state = 'finished') = (result IS NOT NULL))
    ) STRICT;
    CREATE UNIQUE INDEX IF NOT EXISTS active_task_run ON task_runs(task_id) WHERE state IN ('waiting','queued','running');
    CREATE TABLE IF NOT EXISTS task_activity (
        run_id INTEGER NOT NULL REFERENCES task_runs(id) ON DELETE CASCADE,
        sequence INTEGER NOT NULL,
        occurred INTEGER NOT NULL,
        message TEXT NOT NULL,
        PRIMARY KEY(run_id, sequence)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS task_run_files (
        run_id INTEGER NOT NULL REFERENCES task_runs(id) ON DELETE CASCADE,
        port TEXT NOT NULL,
        label TEXT NOT NULL,
        digest TEXT NOT NULL,
        PRIMARY KEY(run_id, port)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS task_saved_files (
        task_id INTEGER NOT NULL REFERENCES task_library(id),
        revision INTEGER NOT NULL REFERENCES task_revisions(id),
        port TEXT NOT NULL,
        label TEXT NOT NULL,
        digest TEXT NOT NULL,
        PRIMARY KEY(task_id, revision, port)
    ) STRICT;";

const RUNS: &str = "SELECT task_runs.id, task_runs.task_id, task_runs.revision, created, scheduled, state,
    title, tags, source, result FROM task_runs JOIN task_revisions ON task_revisions.id = task_runs.revision";

#[derive(Debug, Serialize)]
pub struct TaskRun {
    pub id: i64,
    pub task_id: i64,
    pub revision: i64,
    pub created: i64,
    pub scheduled: Option<i64>,
    pub state: String,
    pub title: String,
    pub tags: Vec<String>,
    #[serde(skip)]
    source: String,
    #[serde(skip)]
    result: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Activity {
    pub occurred: i64,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct Details {
    pub run: TaskRun,
    pub events: Vec<Activity>,
    pub files: BTreeMap<String, String>,
    pub needs: Vec<crate::oouu::FileInput>,
    pub results: Vec<RunOutput>,
    pub comparison: Option<Comparison>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Comparison {
    Ready {
        previous_run: i64,
        updates: Vec<Difference>,
        remaining: usize,
    },
    Unavailable {
        previous_run: i64,
    },
}

#[derive(Debug, Serialize)]
pub struct Difference {
    pub label: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

pub struct Work {
    pub id: i64,
    pub admitted: Admitted,
}

impl Library {
    pub fn copy_task_run(
        &self,
        id: i64,
        template: bool,
    ) -> Result<super::library::Item, LibraryError> {
        let connection = open_control(&self.path)?;
        let run = get_run(&connection, id)?;
        let description = connection.query_row(
            "SELECT description FROM task_revisions WHERE id = ?1",
            [run.revision],
            |row| row.get(0),
        )?;
        let title = if template {
            run.title
        } else {
            format!("Copy of {}", run.title.chars().take(36).collect::<String>())
        };
        let definition = super::library::Definition {
            title,
            description,
            tags: run.tags,
            source: run.source,
        };
        self.insert(definition, template, Some(run.task_id), Some(run.id))
    }

    pub fn start_run(&self, id: i64, key: &RequestKey, now: i64) -> Result<i64, LibraryError> {
        let mut connection = open_control(&self.path)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some((run, task)) = write
            .query_row(
                "SELECT id, task_id FROM task_runs WHERE request_key = ?1",
                [key.as_str()],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()?
        {
            return if task == id {
                Ok(run)
            } else {
                Err(LibraryError::Conflict)
            };
        }
        if write.query_row(
            "SELECT EXISTS(SELECT 1 FROM task_tombstones WHERE request_key = ?1)",
            [key.as_str()],
            |row| row.get::<_, bool>(0),
        )? {
            return Err(LibraryError::Missing);
        }
        let item = read_item(&write, id)?;
        if item.template || item.archived {
            return Err(LibraryError::Conflict);
        }
        let run = enqueue(&write, id, item.revision, None, Some(key.as_str()), now)?;
        write.commit()?;
        Ok(run)
    }

    pub fn recent_runs(&self, before: i64) -> Result<Vec<TaskRun>, LibraryError> {
        let connection = open_control(&self.path)?;
        let sql = format!("{RUNS} WHERE task_runs.id < ?1 ORDER BY task_runs.id DESC LIMIT 50");
        let mut statement = connection.prepare(&sql)?;
        Ok(statement
            .query_map([before], read_run)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn details(&self, id: i64, artifacts: &ArtifactStore) -> Result<Details, LibraryError> {
        let mut connection = open_control(&self.path)?;
        let read = connection.transaction()?;
        let run = get_run(&read, id)?;
        let events = activity(&read, id)?;
        let files = labels(&read, id)?;
        let needs = compiled(&run.source)?
            .graph()
            .inputs
            .iter()
            .filter(|input| run.state == "waiting" && !files.contains_key(&input.name))
            .cloned()
            .collect();
        let results = match &run.result {
            Some(digest) => read_outputs(artifacts, digest)?,
            None => Vec::new(),
        };
        let comparison = compare(&read, &run, artifacts, &results)?;
        Ok(Details {
            run,
            events,
            files,
            needs,
            results,
            comparison,
        })
    }

    pub fn recover_task_runs(&self, now: i64) -> Result<(), LibraryError> {
        let mut connection = open_control(&self.path)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        write.execute(
            "INSERT INTO task_activity
             SELECT id, (SELECT MAX(sequence) + 1 FROM task_activity WHERE run_id = task_runs.id),
                  ?1, 'oouu stopped before this run finished.'
             FROM task_runs WHERE state = 'running'",
            [now],
        )?;
        write.execute(
            "UPDATE task_runs SET state = 'interrupted' WHERE state = 'running'",
            [],
        )?;
        write.commit()?;
        Ok(())
    }

    pub fn cancel_run(&self, id: i64, now: i64) -> Result<(), LibraryError> {
        let mut connection = open_control(&self.path)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transition(
            &write,
            id,
            "UPDATE task_runs SET state = 'cancelled' WHERE id = ?1 AND state IN ('waiting','queued','running')",
            "You cancelled this run.",
            now,
        )?;
        write.commit()?;
        Ok(())
    }

    pub fn finish_run(
        &self,
        id: i64,
        result: Result<ArtifactId, &str>,
        now: i64,
    ) -> Result<(), LibraryError> {
        self.finish_with_dates(id, result, &[], now)
    }

    pub fn finish_with_dates(
        &self,
        id: i64,
        result: Result<ArtifactId, &str>,
        dates: &[DueDate],
        now: i64,
    ) -> Result<(), LibraryError> {
        let mut connection = open_control(&self.path)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = match result {
            Ok(digest) => write.execute(
                "UPDATE task_runs SET state = 'finished', result = ?2 WHERE id = ?1 AND state = 'running'",
                params![id, digest.to_string()],
            )?,
            Err(_) => write.execute(
                "UPDATE task_runs SET state = 'failed' WHERE id = ?1 AND state = 'running'", [id],
            )?,
        };
        if changed != 0 {
            if result.is_ok() {
                due::store_dates(&write, id, dates)?;
            }
            event(
                &write,
                id,
                now,
                result
                    .err()
                    .unwrap_or("The results are ready to open or download."),
            )?;
        }
        write.commit()?;
        Ok(())
    }

    pub fn log_step(&self, id: i64, label: &str, now: i64) -> Result<bool, LibraryError> {
        let mut connection = open_control(&self.path)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let run = get_run(&write, id)?;
        if run.state != "running" {
            return Ok(false);
        }
        event(&write, id, now, &format!("Started {label}."))?;
        write.commit()?;
        Ok(true)
    }
}

pub(super) fn enqueue(
    connection: &Connection,
    task: i64,
    revision: i64,
    scheduled: Option<i64>,
    key: Option<&str>,
    now: i64,
) -> Result<i64, LibraryError> {
    if connection.query_row(
        "SELECT count(*) >= 16 FROM task_runs WHERE state IN ('waiting','queued','running')",
        [],
        |row| row.get::<_, bool>(0),
    )? {
        return Err(LibraryError::Full);
    }
    let changed = connection.execute(
        "INSERT INTO task_runs(task_id, revision, scheduled, request_key, created, state)
         SELECT ?1, ?2, ?3, ?4, ?5, 'waiting'
         WHERE NOT EXISTS(SELECT 1 FROM task_runs WHERE task_id = ?1 AND state IN ('waiting','queued','running'))",
        params![task, revision, scheduled, key, now],
    )?;
    if changed == 0 {
        return Err(LibraryError::Conflict);
    }
    let run = connection.last_insert_rowid();
    event(
        connection,
        run,
        now,
        if scheduled.is_some() {
            "Started from your schedule."
        } else {
            "You started this run."
        },
    )?;
    files::attach_saved(connection, run, task, revision, now)?;
    Ok(run)
}

pub(super) fn compiled(source: &str) -> Result<Compiled, LibraryError> {
    Compiled::parse(source).map_err(|_| JournalError::InvalidRecord.into())
}

fn get_run(connection: &Connection, id: i64) -> Result<TaskRun, LibraryError> {
    connection
        .query_row(&format!("{RUNS} WHERE task_runs.id = ?1"), [id], read_run)
        .optional()?
        .ok_or(LibraryError::Missing)
}

fn read_outputs(artifacts: &ArtifactStore, digest: &str) -> Result<Vec<RunOutput>, JournalError> {
    let reference = digest
        .parse::<ArtifactId>()
        .map_err(|_| JournalError::InvalidRecord)?;
    let record = artifacts.read(reference)?;
    serde_json::from_slice(&record).map_err(|_| JournalError::InvalidRecord)
}

fn facts(results: &[RunOutput]) -> BTreeMap<(&str, &str), &str> {
    results
        .iter()
        .flat_map(|result| {
            result
                .facts
                .iter()
                .map(|(key, value)| ((result.name.as_str(), key.as_str()), value.as_str()))
        })
        .collect()
}

fn compare(
    connection: &Connection,
    run: &TaskRun,
    artifacts: &ArtifactStore,
    results: &[RunOutput],
) -> Result<Option<Comparison>, LibraryError> {
    let current = facts(results);
    if current.is_empty() {
        return Ok(None);
    }
    let previous: Option<(i64, String)> = connection
        .query_row(
            "SELECT id, result FROM task_runs WHERE task_id = ?1 AND revision = ?2
         AND state = 'finished' AND id < ?3 ORDER BY id DESC LIMIT 1",
            params![run.task_id, run.revision, run.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((previous_run, digest)) = previous else {
        return Ok(None);
    };
    let Ok(previous_results) = read_outputs(artifacts, &digest) else {
        return Ok(Some(Comparison::Unavailable { previous_run }));
    };
    let previous = facts(&previous_results);
    if previous.is_empty() {
        return Ok(None);
    }
    let keys: BTreeSet<_> = previous.keys().chain(current.keys()).collect();
    let mut differences = keys.into_iter().filter_map(|key| {
        let before = previous.get(key).copied();
        let after = current.get(key).copied();
        (before != after).then_some((key.1, before, after))
    });
    let updates = differences
        .by_ref()
        .take(50)
        .map(|(label, before, after)| Difference {
            label: label.into(),
            before: before.map(str::to_owned),
            after: after.map(str::to_owned),
        })
        .collect();
    Ok(Some(Comparison::Ready {
        previous_run,
        updates,
        remaining: differences.count(),
    }))
}

fn read_run(row: &Row<'_>) -> rusqlite::Result<TaskRun> {
    let tags = serde_json::from_str(&row.get::<_, String>(7)?).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok(TaskRun {
        id: row.get(0)?,
        task_id: row.get(1)?,
        revision: row.get(2)?,
        created: row.get(3)?,
        scheduled: row.get(4)?,
        state: row.get(5)?,
        title: row.get(6)?,
        tags,
        source: row.get(8)?,
        result: row.get(9)?,
    })
}

pub(super) fn event(
    connection: &Connection,
    id: i64,
    now: i64,
    message: &str,
) -> Result<(), LibraryError> {
    connection.execute(
        "INSERT INTO task_activity(run_id, sequence, occurred, message)
         SELECT ?1, COALESCE(MAX(sequence), 0) + 1, ?2, ?3 FROM task_activity WHERE run_id = ?1",
        params![id, now, message],
    )?;
    Ok(())
}

fn activity(connection: &Connection, id: i64) -> Result<Vec<Activity>, LibraryError> {
    let mut statement = connection.prepare(
        "SELECT occurred, message FROM task_activity WHERE run_id = ?1 ORDER BY sequence LIMIT 128",
    )?;
    Ok(statement
        .query_map([id], |row| {
            Ok(Activity {
                occurred: row.get(0)?,
                message: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

fn transition(
    connection: &Connection,
    id: i64,
    sql: &str,
    message: &str,
    now: i64,
) -> Result<(), LibraryError> {
    if connection.execute(sql, [id])? == 0 {
        return Err(LibraryError::Conflict);
    }
    event(connection, id, now, message)
}

fn labels(connection: &Connection, run: i64) -> Result<BTreeMap<String, String>, LibraryError> {
    let mut statement =
        connection.prepare("SELECT port, label FROM task_run_files WHERE run_id = ?1")?;
    Ok(statement
        .query_map([run], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<BTreeMap<_, _>>>()?)
}

#[test]
fn run_admission_is_idempotent_and_activity_keeps_the_saved_revision() {
    use super::{RunJournal, library::Definition};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("runs.sqlite3");
    let _journal = RunJournal::open(&path).unwrap();
    let library = Library::new(&path);
    let definition = Definition {
        title: "Weekly sales".into(),
        description: "".into(),
        tags: vec![],
        source: include_str!("../../../../examples/oouu/sales-to-email.oouu").into(),
    };
    let task = library.create(definition.clone(), false).unwrap();
    let key = RequestKey::parse("0123456789abcdef0123456789abcdef").unwrap();
    let run = library.start_run(task.id, &key, 5).unwrap();
    assert_eq!(library.start_run(task.id, &key, 6).unwrap(), run);
    let alternative = Definition {
        source: include_str!("../../../../examples/oouu/positive-sales.oouu").into(),
        ..definition
    };
    let updated = library.update(task.id, task.revision, alternative).unwrap();
    let copy = library.copy_task_run(run, false).unwrap();
    assert_eq!(copy.copied_run, Some(run));
    assert!(copy.definition.source.contains("workflow sales-to-email"));
    assert_ne!(updated.revision, task.revision);
    let saved = library
        .details(run, &ArtifactStore::open(root.path()).unwrap())
        .unwrap();
    assert_eq!(saved.run.revision, task.revision);
    assert_eq!(saved.needs[0].name, "orders");
    assert_eq!(saved.events[1].message, "Waiting for a file.");
    library.cancel_run(run, 7).unwrap();
    assert_eq!(library.recent_runs(99).unwrap()[0].state, "cancelled");
}
