//! Explicit folder grants and per-revision watched file selections.

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;

use super::library::{Library, LibraryError, read_item};
use super::task_runs::{compiled, event};
use super::{JournalError, open_control};
use crate::oouu::PortType;

pub(super) const VERSION: i64 = 14;
pub(super) const MIGRATION: &str = "
    CREATE TABLE IF NOT EXISTS folder_grant (
        id INTEGER PRIMARY KEY CHECK(id = 1),
        identity TEXT NOT NULL,
        version INTEGER NOT NULL,
        connected INTEGER NOT NULL CHECK(connected IN (0, 1))
    ) STRICT;
    CREATE TABLE IF NOT EXISTS task_watch (
        task_id INTEGER NOT NULL REFERENCES task_library(id),
        revision INTEGER NOT NULL REFERENCES task_revisions(id),
        port TEXT NOT NULL,
        prefix TEXT NOT NULL,
        PRIMARY KEY(task_id, revision, port)
    ) STRICT;";

#[derive(Debug, Serialize)]
pub struct WatchRule {
    pub port: String,
    pub prefix: String,
}

#[derive(Clone, Debug)]
pub struct FolderGrant {
    pub identity: String,
    pub version: i64,
}

#[derive(Debug)]
pub struct WatchJob {
    pub run: i64,
    pub task: i64,
    pub port: String,
    pub prefix: String,
    pub suffix: &'static str,
    pub grant: FolderGrant,
}

impl Library {
    pub fn folder_grant(&self) -> Result<Option<FolderGrant>, LibraryError> {
        read_grant(&open_control(&self.path)?)
    }

    pub fn connect_folder(&self, identity: &str) -> Result<(), LibraryError> {
        if identity.len() > 64
            || identity.is_empty()
            || !identity
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b':')
        {
            return Err(LibraryError::Invalid(
                "The folder could not be identified.".into(),
            ));
        }
        open_control(&self.path)?.execute(
            "INSERT INTO folder_grant VALUES (1, ?1, 1, 1)
             ON CONFLICT(id) DO UPDATE SET identity = excluded.identity, connected = 1, version = version + 1",
            [identity],
        )?;
        Ok(())
    }

    pub fn disconnect_folder(&self) -> Result<(), LibraryError> {
        open_control(&self.path)?
            .execute("UPDATE folder_grant SET connected = 0 WHERE id = 1", [])?;
        Ok(())
    }

    pub fn watched_rules(&self, task: i64) -> Result<Vec<WatchRule>, LibraryError> {
        let connection = open_control(&self.path)?;
        let revision = read_item(&connection, task)?.revision;
        let mut statement = connection.prepare(
            "SELECT port, prefix FROM task_watch
            WHERE task_id = ?1 AND revision = ?2 ORDER BY port",
        )?;
        Ok(statement
            .query_map(params![task, revision], |row| {
                Ok(WatchRule {
                    port: row.get(0)?,
                    prefix: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn configure_watch(
        &self,
        task: i64,
        revision: i64,
        port: &str,
        prefix: &str,
    ) -> Result<(), LibraryError> {
        let mut connection = open_control(&self.path)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = read_item(&write, task)?;
        let plan = compiled(&current.definition.source)?;
        if current.revision != revision || current.template || current.archived {
            return Err(LibraryError::Conflict);
        }
        if !plan.graph().inputs.iter().any(|input| input.name == port) {
            return Err(LibraryError::Invalid(
                "Choose a file input for this task.".into(),
            ));
        }
        if prefix.is_empty() {
            write.execute(
                "DELETE FROM task_watch WHERE task_id = ?1 AND revision = ?2 AND port = ?3",
                params![task, revision, port],
            )?;
        } else {
            if read_grant(&write)?.is_none() {
                return Err(LibraryError::Invalid(
                    "Connect the watched folder first.".into(),
                ));
            }
            if prefix.len() > 100
                || prefix.starts_with('.')
                || prefix.contains(['/', '\\'])
                || prefix.chars().any(char::is_control)
            {
                return Err(LibraryError::Invalid(
                    "Enter a file name or its first few letters.".into(),
                ));
            }
            write.execute(
                "INSERT INTO task_watch(task_id, revision, port, prefix) VALUES (?1, ?2, ?3, ?4)
                ON CONFLICT(task_id, revision, port) DO UPDATE SET prefix = excluded.prefix",
                params![task, revision, port, prefix],
            )?;
        }
        write.commit()?;
        Ok(())
    }

    pub fn waiting_watches(&self) -> Result<Vec<WatchJob>, LibraryError> {
        let connection = open_control(&self.path)?;
        let Some(grant) = read_grant(&connection)? else {
            return Ok(Vec::new());
        };
        let mut statement = connection.prepare(
            "SELECT r.id, r.task_id, w.port, w.prefix, v.source
             FROM task_runs r JOIN task_watch w ON r.revision = w.revision
             JOIN task_revisions v ON v.id = r.revision
             JOIN task_schedules s ON s.task_id = r.task_id
             JOIN task_library t ON t.id = r.task_id
             WHERE r.state = 'waiting' AND r.scheduled IS NOT NULL AND s.next_at IS NOT NULL
               AND t.archived = 0 AND NOT EXISTS(
                 SELECT 1 FROM task_run_files f WHERE f.run_id = r.id AND f.port = w.port)
               AND NOT EXISTS(
                 SELECT 1 FROM task_activity a WHERE a.run_id = r.id AND a.message LIKE 'Several matching files%')
             ORDER BY r.id, w.port LIMIT 8",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get::<_, String>(2)?,
                row.get(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;
        rows.map(|row| {
            let (run, task, port, prefix, source) = row?;
            let plan = compiled(&source)?;
            let input = plan
                .graph()
                .inputs
                .iter()
                .find(|input| input.name == port)
                .ok_or(JournalError::InvalidRecord)?;
            let suffix = if input.kind == PortType::Csv {
                ".csv"
            } else {
                ".xlsx"
            };
            Ok(WatchJob {
                run,
                task,
                port,
                prefix,
                suffix,
                grant: grant.clone(),
            })
        })
        .collect()
    }

    pub fn seen_watched_file(
        &self,
        job: &WatchJob,
        name: &str,
        digest: &str,
    ) -> Result<bool, LibraryError> {
        Ok(open_control(&self.path)?.query_row(
            "SELECT EXISTS(SELECT 1 FROM task_run_files f JOIN task_runs r ON r.id = f.run_id
             WHERE r.task_id = ?1 AND f.port = ?2 AND f.label = ?3 AND f.digest = ?4)",
            params![job.task, job.port, name, digest],
            |row| row.get(0),
        )?)
    }

    pub fn log_folder_wait(
        &self,
        job: &WatchJob,
        message: &str,
        now: i64,
    ) -> Result<(), LibraryError> {
        let mut connection = open_control(&self.path)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if check_watch(&write, job).is_ok() {
            let previous: String = write.query_row(
                "SELECT message FROM task_activity WHERE run_id = ?1
                ORDER BY sequence DESC LIMIT 1",
                [job.run],
                |row| row.get(0),
            )?;
            if previous != message {
                event(&write, job.run, now, message)?;
            }
        }
        write.commit()?;
        Ok(())
    }
}

pub(super) fn check_watch(connection: &Connection, job: &WatchJob) -> Result<(), LibraryError> {
    let valid = connection.query_row(
        "SELECT EXISTS(
        SELECT 1 FROM folder_grant g JOIN task_runs r ON r.id = ?1
        JOIN task_watch w ON w.revision = r.revision AND w.port = ?2
        JOIN task_schedules s ON s.task_id = r.task_id
        JOIN task_library t ON t.id = r.task_id
        WHERE g.connected = 1 AND g.version = ?3 AND g.identity = ?4
          AND w.prefix = ?5 AND s.next_at IS NOT NULL AND t.archived = 0 AND r.state = 'waiting')",
        params![
            job.run,
            job.port,
            job.grant.version,
            job.grant.identity,
            job.prefix
        ],
        |row| row.get::<_, bool>(0),
    )?;
    if !valid {
        return Err(LibraryError::Conflict);
    }
    Ok(())
}

fn read_grant(connection: &Connection) -> Result<Option<FolderGrant>, LibraryError> {
    Ok(connection
        .query_row(
            "SELECT identity, version FROM folder_grant WHERE id = 1 AND connected = 1",
            [],
            |row| {
                Ok(FolderGrant {
                    identity: row.get(0)?,
                    version: row.get(1)?,
                })
            },
        )
        .optional()?)
}

#[test]
fn revokes_an_in_flight_folder_grant_and_keeps_the_occurrence_waiting() {
    use crate::artifact::ArtifactStore;
    use crate::journal::{RunJournal, library::Definition};
    use crate::schedule::{Repeat, ScheduleRule};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("runs.sqlite3");
    let _owner = RunJournal::open(&path).unwrap();
    let library = Library::new(&path);
    let snapshots = ArtifactStore::open_snapshots(root.path()).unwrap();
    let task = library
        .create(
            Definition {
                title: "Weekly sales".into(),
                tags: vec![],
                description: "".into(),
                source: include_str!("../../../../examples/oouu/sales-to-email.oouu").into(),
            },
            false,
        )
        .unwrap();
    assert!(
        library
            .configure_watch(task.id, task.revision, "orders", "sales-")
            .is_err()
    );
    library.connect_folder("12:34").unwrap();
    assert!(
        library
            .configure_watch(task.id, task.revision, "orders", "../sys")
            .is_err()
    );
    library
        .configure_watch(task.id, task.revision, "orders", "sales-")
        .unwrap();
    let rule = ScheduleRule {
        repeat: Repeat::Daily,
        time: "08:00".into(),
        zone: "UTC".into(),
    };
    let next = library
        .set_task_schedule(task.id, task.revision, &rule, 0)
        .unwrap()[0];
    assert!(library.admit_scheduled(next).unwrap());
    let incoming = library.waiting_watches().unwrap().pop().unwrap();
    let file = include_bytes!("../../../../examples/sales-previous.fixture.csv");
    assert_eq!(incoming.prefix, "sales-");
    library.disconnect_folder().unwrap();
    assert!(library.waiting_watches().unwrap().is_empty());
    assert!(matches!(
        library.attach_watched_file(&incoming, "sales-week.csv", file, &snapshots, next),
        Err(LibraryError::Conflict)
    ));
    library.connect_folder("12:34").unwrap();
    let incoming = library.waiting_watches().unwrap().pop().unwrap();
    library
        .attach_watched_file(&incoming, "sales-week.csv", file, &snapshots, next)
        .unwrap();
    assert!(
        library
            .seen_watched_file(
                &incoming,
                "sales-week.csv",
                &crate::artifact::ArtifactId::of(file).to_string()
            )
            .unwrap()
    );
    assert!(library.claim_run(&snapshots, next).unwrap().is_some());
}
