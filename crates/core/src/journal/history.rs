//! Read-only queries over the durable run projection.

use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row};

use super::queue::{RETRY_VERSION, current_demo};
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
    pub retry_of: Option<i64>,
    pub retryable: bool,
}

#[derive(Debug, Eq, PartialEq)]
pub enum RunStatus {
    Queued,
    Running,
    Cancelling,
    Cancelled,
    Succeeded(ArtifactId),
    Failed,
    Interrupted,
    DemoRevisionChanged,
}

impl RunHistory {
    pub fn open(path: &Path) -> Result<Self, JournalError> {
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let fields = match version {
            1 => "id, workflow_id, state, artifact_id, NULL, 0, 0, NULL, NULL",
            2 | 3 => "id, workflow_id, state, artifact_id, failure_reason, 0, 0, NULL, NULL",
            4 => {
                "id, workflow_id, state, artifact_id, failure_reason, cancel_requested,
                 0, NULL, NULL"
            }
            5..=super::leases::VERSION => {
                "id, workflow_id, state, artifact_id, failure_reason, cancel_requested,
                 EXISTS(SELECT 1 FROM demo_jobs WHERE run_id = runs.id AND claimed = 0), NULL, NULL"
            }
            RETRY_VERSION..=SCHEMA_VERSION => {
                "id, workflow_id, state, artifact_id, failure_reason, cancel_requested,
                 EXISTS(SELECT 1 FROM demo_jobs WHERE run_id = runs.id AND claimed = 0),
                 (SELECT retry_of FROM demo_jobs WHERE run_id = runs.id),
                 (SELECT runs.workflow_digest FROM demo_jobs WHERE run_id = runs.id AND claimed = 1
                    AND NOT EXISTS(SELECT 1 FROM demo_jobs WHERE retry_of = runs.id))"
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
    queued: bool,
    retry_of: Option<i64>,
    retry_digest: Option<Vec<u8>>,
}

fn read_row(row: &Row<'_>) -> rusqlite::Result<StoredRow> {
    Ok(StoredRow {
        id: row.get(0)?,
        workflow_id: row.get(1)?,
        state: row.get(2)?,
        artifact: row.get(3)?,
        reason: row.get(4)?,
        cancel_requested: row.get(5)?,
        queued: row.get(6)?,
        retry_of: row.get(7)?,
        retry_digest: row.get(8)?,
    })
}

impl RunRecord {
    fn from_row(row: StoredRow) -> Result<Self, JournalError> {
        let status = match (
            row.state.as_str(),
            row.artifact,
            row.reason.as_deref(),
            row.cancel_requested,
            row.queued,
        ) {
            ("running", None, None, false, true) => RunStatus::Queued,
            ("running", None, None, false, false) => RunStatus::Running,
            ("running", None, None, true, _) => RunStatus::Cancelling,
            ("failed", None, Some("cancelled"), true, false) => RunStatus::Cancelled,
            ("failed", None, None, false, false) => RunStatus::Failed,
            ("failed", None, Some("interrupted" | "lease_expired"), false, false) => {
                RunStatus::Interrupted
            }
            ("failed", None, Some("demo_revision_changed"), false, false) => {
                RunStatus::DemoRevisionChanged
            }
            ("succeeded", Some(artifact), None, false, false) => {
                RunStatus::Succeeded(artifact.parse().map_err(JournalError::Io)?)
            }
            _ => return Err(JournalError::InvalidRecord),
        };
        let retryable = matches!(status, RunStatus::Interrupted)
            && row
                .retry_digest
                .is_some_and(|digest| current_demo(&row.workflow_id, &digest).is_some());
        Ok(Self {
            id: row.id,
            workflow_id: row.workflow_id,
            status,
            retry_of: row.retry_of,
            retryable,
        })
    }
}
