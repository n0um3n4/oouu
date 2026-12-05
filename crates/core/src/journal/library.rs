//! Saved tasks, templates and immutable workflow revisions.

use std::fmt;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use super::{JournalError, open_control};
use crate::oouu::Compiled;

pub(super) const VERSION: i64 = 10;
pub(super) const MIGRATION: &str = "
    CREATE TABLE IF NOT EXISTS task_library (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        template INTEGER NOT NULL CHECK(template IN (0, 1)),
        archived INTEGER NOT NULL DEFAULT 0 CHECK(archived IN (0, 1)),
        copied_from INTEGER REFERENCES task_library(id)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS task_revisions (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        task_id INTEGER NOT NULL REFERENCES task_library(id),
        title TEXT NOT NULL,
        description TEXT NOT NULL,
        tags TEXT NOT NULL,
        source TEXT NOT NULL
    ) STRICT;
    CREATE INDEX IF NOT EXISTS revisions_by_task ON task_revisions(task_id, id DESC);";

pub(super) const LINEAGE_VERSION: i64 = 13;
pub(super) const LINEAGE_MIGRATION: &str = "CREATE TABLE IF NOT EXISTS task_copies (
    task_id INTEGER PRIMARY KEY REFERENCES task_library(id),
    run_id INTEGER REFERENCES task_runs(id) ON DELETE SET NULL
) STRICT;";

const SELECT_ITEM: &str = "SELECT task_library.id, task_library.template, task_library.archived,
    task_library.copied_from, task_revisions.id, task_revisions.title, task_revisions.description,
    task_revisions.tags, task_revisions.source, task_copies.run_id, task_schedules.next_at,
    CASE WHEN active.state = 'waiting' THEN active.id END
    FROM task_library JOIN task_revisions ON task_revisions.task_id = task_library.id
    LEFT JOIN task_copies ON task_copies.task_id = task_library.id
    LEFT JOIN task_schedules ON task_schedules.task_id = task_library.id
    LEFT JOIN task_runs AS active ON active.task_id = task_library.id
      AND active.state IN ('waiting', 'queued', 'running')";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    pub source: String,
}

impl Definition {
    fn checked(mut self) -> Result<Self, LibraryError> {
        self.title = self.title.trim().to_owned();
        self.description = self.description.trim().to_owned();
        if self.title.is_empty()
            || self.title.len() > 160
            || self.title.chars().any(char::is_control)
            || self.description.len() > 512
            || self.tags.len() > 12
        {
            return Err(LibraryError::Invalid(
                "Check the task name, description, and tags.".into(),
            ));
        }
        for tag in &mut self.tags {
            *tag = tag.trim().to_owned();
            if tag.is_empty() || tag.len() > 48 || tag.chars().any(char::is_control) {
                return Err(LibraryError::Invalid(
                    "Use a short name for each tag.".into(),
                ));
            }
        }
        self.tags.sort_by_key(|tag| tag.to_lowercase());
        self.tags
            .dedup_by(|left, right| left.to_lowercase() == right.to_lowercase());
        self.source = Compiled::parse(&self.source)
            .map_err(|error| LibraryError::Invalid(error.to_string()))?
            .source();
        Ok(self)
    }
}

#[derive(Debug, Serialize)]
pub struct Item {
    pub id: i64,
    pub template: bool,
    pub archived: bool,
    pub copied_from: Option<i64>,
    pub copied_run: Option<i64>,
    pub revision: i64,
    pub next_at: Option<i64>,
    pub waiting_run: Option<i64>,
    #[serde(flatten)]
    pub definition: Definition,
}

#[derive(Debug)]
pub enum LibraryError {
    Journal(JournalError),
    Invalid(String),
    Missing,
    Conflict,
    Full,
}

impl fmt::Display for LibraryError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Journal(error) if error.is_storage_exhausted() => {
                out.write_str("Free space where oouu keeps your work.")
            }
            Self::Journal(_) => out.write_str("Could not open or save your work. Try again."),
            Self::Invalid(message) => out.write_str(message),
            Self::Missing => out.write_str("This task or template could not be found."),
            Self::Conflict => out.write_str("This task changed. Reopen it before saving."),
            Self::Full => out.write_str("The task library is full."),
        }
    }
}

impl std::error::Error for LibraryError {}

impl From<JournalError> for LibraryError {
    fn from(error: JournalError) -> Self {
        Self::Journal(error)
    }
}

impl From<rusqlite::Error> for LibraryError {
    fn from(error: rusqlite::Error) -> Self {
        JournalError::from(error).into()
    }
}

#[derive(Clone)]
pub struct Library {
    pub(super) path: PathBuf,
}

impl Library {
    pub fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
        }
    }

    pub fn list(&self, template: bool, after: i64) -> Result<Vec<Item>, LibraryError> {
        let connection = open_control(&self.path)?;
        let sql = format!("{SELECT_ITEM}
            WHERE task_library.template = ?1 AND task_library.id > ?2 AND task_library.archived = 0
              AND task_revisions.id = (SELECT MAX(id) FROM task_revisions WHERE task_id = task_library.id)
            ORDER BY task_library.id LIMIT 50");
        let mut statement = connection.prepare(&sql)?;
        let rows = statement.query_map(params![template, after], item)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn get(&self, id: i64) -> Result<Item, LibraryError> {
        read_item(&open_control(&self.path)?, id)
    }

    pub fn create(&self, definition: Definition, template: bool) -> Result<Item, LibraryError> {
        self.insert(definition.checked()?, template, None, None)
    }

    pub fn copy(&self, id: i64, template: bool) -> Result<Item, LibraryError> {
        let mut definition = self.get(id)?.definition;
        if !template {
            definition.title = format!(
                "Copy of {}",
                definition.title.chars().take(36).collect::<String>()
            );
        }
        self.insert(definition, template, Some(id), None)
    }

    pub(super) fn insert(
        &self,
        definition: Definition,
        template: bool,
        parent: Option<i64>,
        copied_run: Option<i64>,
    ) -> Result<Item, LibraryError> {
        let mut connection = open_control(&self.path)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if write.query_row("SELECT count(*) >= 1000 FROM task_library", [], |row| {
            row.get::<_, bool>(0)
        })? {
            return Err(LibraryError::Full);
        }
        write.execute(
            "INSERT INTO task_library(template, copied_from) VALUES (?1, ?2)",
            params![template, parent],
        )?;
        let id = write.last_insert_rowid();
        let revision = insert_revision(&write, id, &definition)?;
        if let Some(run) = copied_run {
            write.execute(
                "INSERT INTO task_copies(task_id, run_id) VALUES (?1, ?2)",
                params![id, run],
            )?;
        }
        write.commit()?;
        Ok(Item {
            id,
            template,
            archived: false,
            copied_from: parent,
            copied_run,
            revision,
            next_at: None,
            waiting_run: None,
            definition,
        })
    }

    pub fn update(
        &self,
        id: i64,
        expected: i64,
        definition: Definition,
    ) -> Result<Item, LibraryError> {
        let definition = definition.checked()?;
        let mut connection = open_control(&self.path)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let previous = read_item(&write, id)?;
        if previous.revision != expected || previous.archived {
            return Err(LibraryError::Conflict);
        }
        let revision = insert_revision(&write, id, &definition)?;
        write.commit()?;
        Ok(Item {
            revision,
            definition,
            ..previous
        })
    }

    pub fn archive(&self, id: i64) -> Result<(), LibraryError> {
        let changed = open_control(&self.path)?
            .execute("UPDATE task_library SET archived = 1 WHERE id = ?1", [id])?;
        if changed == 0 {
            return Err(LibraryError::Missing);
        }
        Ok(())
    }
}

pub(super) fn read_item(connection: &Connection, id: i64) -> Result<Item, LibraryError> {
    let sql =
        format!("{SELECT_ITEM} WHERE task_library.id = ?1 ORDER BY task_revisions.id DESC LIMIT 1");
    connection
        .query_row(&sql, [id], item)
        .optional()?
        .ok_or(LibraryError::Missing)
}

fn insert_revision(
    connection: &Connection,
    id: i64,
    definition: &Definition,
) -> Result<i64, LibraryError> {
    let tags = serde_json::to_string(&definition.tags).map_err(|_| JournalError::InvalidRecord)?;
    connection.execute(
        "INSERT INTO task_revisions(task_id, title, description, tags, source) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, definition.title, definition.description, tags, definition.source],
    )?;
    Ok(connection.last_insert_rowid())
}

fn item(row: &Row<'_>) -> rusqlite::Result<Item> {
    let tags = serde_json::from_str(&row.get::<_, String>(7)?).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok(Item {
        id: row.get(0)?,
        template: row.get(1)?,
        archived: row.get(2)?,
        copied_from: row.get(3)?,
        copied_run: row.get(9)?,
        revision: row.get(4)?,
        next_at: row.get(10)?,
        waiting_run: row.get(11)?,
        definition: Definition {
            title: row.get(5)?,
            description: row.get(6)?,
            tags,
            source: row.get(8)?,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::RunJournal;

    fn definition() -> Definition {
        Definition {
            title: " Weekly sales ".into(),
            description: "Summarize the latest weekly sales.".into(),
            tags: vec!["Weekly".into(), " Finance ".into(), "finance".into()],
            source: include_str!("../../../../examples/oouu/sales-to-email.oouu").into(),
        }
    }

    #[test]
    fn saves_tagged_templates_and_independent_copies_across_restart() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("runs.sqlite3");
        let journal = RunJournal::open(&path).unwrap();
        let library = Library::new(&path);
        let template = library.create(definition(), true).unwrap();
        let task = library.copy(template.id, false).unwrap();
        let copy = library.copy(task.id, true).unwrap();
        assert_eq!(task.copied_from, Some(template.id));
        assert_eq!(copy.copied_from, Some(task.id));
        assert_eq!(library.list(true, 0).unwrap().len(), 2);
        assert!(library.list(false, task.id).unwrap().is_empty());
        let current = library
            .update(task.id, task.revision, definition())
            .unwrap();
        assert!(current.revision > task.revision);
        assert!(matches!(
            library.update(task.id, task.revision, definition()),
            Err(LibraryError::Conflict)
        ));
        drop(journal);
        let _owner = RunJournal::open(&path).unwrap();
        let reopened = Library::new(&path);
        assert_eq!(
            reopened.get(task.id).unwrap().definition.tags,
            ["Finance", "Weekly"]
        );
        assert_eq!(
            reopened.get(template.id).unwrap().revision,
            template.revision
        );
        reopened.archive(task.id).unwrap();
        assert!(reopened.list(false, 0).unwrap().is_empty());
        assert!(reopened.get(task.id).unwrap().archived);
        assert!(matches!(reopened.archive(99), Err(LibraryError::Missing)));
    }

    #[test]
    fn refuses_invalid_revisions_before_saving() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("runs.sqlite3");
        let _owner = RunJournal::open(&path).unwrap();
        let library = Library::new(&path);
        for definition in [
            Definition {
                title: "".into(),
                ..definition()
            },
            Definition {
                tags: vec![" ".into()],
                ..definition()
            },
            Definition {
                source: "oouu 99".into(),
                ..definition()
            },
        ] {
            assert!(matches!(
                library.create(definition, false),
                Err(LibraryError::Invalid(_))
            ));
        }
        assert!(library.list(false, 0).unwrap().is_empty());
    }
}
