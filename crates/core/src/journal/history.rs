//! Read-only queries over the durable run projection.

use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row};

use crate::artifact::ArtifactId;
use crate::journal::{BUSY_TIMEOUT, JournalError, SCHEMA_VERSION};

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
    Cancelling,
    Cancelled,
    Succeeded(ArtifactId),
    Failed,
    Interrupted,
}

impl RunHistory {
    pub fn open(path: &Path) -> Result<Self, JournalError> {
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let fields = match version {
            1 => "id, workflow_id, state, artifact_id, NULL, 0",
            2 | 3 => "id, workflow_id, state, artifact_id, failure_reason, 0",
            SCHEMA_VERSION => {
                "id, workflow_id, state, artifact_id, failure_reason, cancel_requested"
            }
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
    cancel_requested: bool,
}

fn read_row(row: &Row<'_>) -> rusqlite::Result<StoredRow> {
    Ok(StoredRow {
        id: row.get(0)?,
        workflow_id: row.get(1)?,
        state: row.get(2)?,
        artifact: row.get(3)?,
        reason: row.get(4)?,
        cancel_requested: row.get(5)?,
    })
}

impl RunRecord {
    fn from_row(row: StoredRow) -> Result<Self, JournalError> {
        let status = match (
            row.state.as_str(),
            row.artifact,
            row.reason.as_deref(),
            row.cancel_requested,
        ) {
            ("running", None, None, false) => RunStatus::Running,
            ("running", None, None, true) => RunStatus::Cancelling,
            ("failed", None, Some("cancelled"), true) => RunStatus::Cancelled,
            ("failed", None, None, false) => RunStatus::Failed,
            ("failed", None, Some("interrupted"), false) => RunStatus::Interrupted,
            ("succeeded", Some(artifact), None, false) => {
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
