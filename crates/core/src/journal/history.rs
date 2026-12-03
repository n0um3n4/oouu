//! Read-only queries over the durable run projection.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row};

use crate::artifact::ArtifactId;
use crate::journal::JournalError;

const HISTORY_LIMIT: i64 = 50;

pub struct RunHistory {
    connection: Connection,
    fields: &'static str,
}

#[derive(Debug, Eq, PartialEq)]
pub struct RunRecord {
    pub id: i64,
    pub workflow_id: String,
    pub status: RunStatus,
}

#[derive(Debug, Eq, PartialEq)]
pub enum RunStatus {
    Running,
    Succeeded(ArtifactId),
    Failed,
    Interrupted,
}

impl RunHistory {
    pub fn open(path: &Path) -> Result<Self, JournalError> {
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.busy_timeout(Duration::from_millis(250))?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let fields = match version {
            1 => "id, workflow_id, state, artifact_id, NULL",
            2 | 3 => "id, workflow_id, state, artifact_id, failure_reason",
            other => return Err(JournalError::UnsupportedSchema(other)),
        };
        Ok(Self { connection, fields })
    }

    pub fn recent(&self) -> Result<Vec<RunRecord>, JournalError> {
        let query = format!("SELECT {} FROM runs ORDER BY id DESC LIMIT ?1", self.fields);
        let mut statement = self.connection.prepare(&query)?;
        statement
            .query_map([HISTORY_LIMIT], read_row)?
            .map(|row| {
                row.map_err(JournalError::from)
                    .and_then(RunRecord::from_row)
            })
            .collect()
    }

    pub fn get(&self, id: i64) -> Result<Option<RunRecord>, JournalError> {
        let query = format!("SELECT {} FROM runs WHERE id = ?1", self.fields);
        self.connection
            .query_row(&query, [id], read_row)
            .optional()?
            .map(RunRecord::from_row)
            .transpose()
    }
}

struct StoredRow {
    id: i64,
    workflow_id: String,
    state: String,
    artifact: Option<String>,
    reason: Option<String>,
}

fn read_row(row: &Row<'_>) -> rusqlite::Result<StoredRow> {
    Ok(StoredRow {
        id: row.get(0)?,
        workflow_id: row.get(1)?,
        state: row.get(2)?,
        artifact: row.get(3)?,
        reason: row.get(4)?,
    })
}

impl RunRecord {
    fn from_row(row: StoredRow) -> Result<Self, JournalError> {
        let status = match (row.state.as_str(), row.artifact, row.reason.as_deref()) {
            ("running", None, None) => RunStatus::Running,
            ("failed", None, None) => RunStatus::Failed,
            ("failed", None, Some("interrupted")) => RunStatus::Interrupted,
            ("succeeded", Some(artifact), None) => {
                RunStatus::Succeeded(artifact.parse().map_err(JournalError::Io)?)
            }
            _ => return Err(JournalError::InvalidRecord),
        };
        Ok(Self {
            id: row.id,
            workflow_id: row.workflow_id,
            status,
        })
    }
}
