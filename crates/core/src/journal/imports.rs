//! The latest import receipt, guarded by the preview journal's writer lock.

use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::queue::RequestKey;
use super::{JournalError, SCHEMA_VERSION, open_control};
use crate::artifact::ArtifactId;
use crate::sales_summary::{SalesFormat, SalesSummary};

pub(super) const VERSION: i64 = 6;
pub(super) const MIGRATION: &str = "CREATE TABLE import_receipt (
    slot INTEGER PRIMARY KEY CHECK(slot = 1),
    generation INTEGER NOT NULL CHECK(generation > 0),
    request_key TEXT NOT NULL CHECK(length(request_key) = 32),
    format TEXT NOT NULL CHECK(format IN ('csv', 'xlsx')),
    source_digest TEXT NOT NULL CHECK(length(source_digest) = 64),
    status TEXT NOT NULL CHECK(status IN ('running', 'complete', 'rejected', 'unavailable', 'interrupted')),
    summary BLOB CHECK(length(summary) BETWEEN 1 AND 65536),
    summary_digest TEXT CHECK(length(summary_digest) = 64),
    CHECK((status = 'complete') = (summary IS NOT NULL)),
    CHECK((summary IS NULL) = (summary_digest IS NULL))
) STRICT;";
pub(super) const MEMORY_VERSION: i64 = 9;
pub(super) const MEMORY_MIGRATION: &str =
    "ALTER TABLE import_receipt ADD COLUMN failure_reason TEXT
    CHECK(failure_reason IS NULL OR (status = 'unavailable' AND failure_reason = 'low_memory'));";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportIdentity {
    pub key: RequestKey,
    pub format: SalesFormat,
    pub source: ArtifactId,
}

#[derive(Debug, Eq, PartialEq)]
pub enum ImportCompletion {
    Complete(SalesSummary),
    Rejected,
    LowMemory,
    Unavailable,
}

#[derive(Debug, Eq, PartialEq)]
pub enum ImportStatus {
    Running,
    Finished(ImportCompletion),
    Interrupted,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ImportReceipt {
    pub identity: ImportIdentity,
    pub status: ImportStatus,
}

#[derive(Debug)]
#[must_use]
pub struct ActiveImport {
    identity: ImportIdentity,
    generation: i64,
}

pub struct ImportJournal {
    connection: Connection,
    _writer_lock: Arc<File>,
}

impl ImportJournal {
    pub(super) fn recover(path: &Path, writer_lock: Arc<File>) -> Result<Self, JournalError> {
        let mut connection = open_control(path)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        read_receipt(&transaction, SCHEMA_VERSION)?;
        transaction.execute(
            "UPDATE import_receipt SET status = 'interrupted' WHERE status = 'running'",
            [],
        )?;
        transaction.commit()?;
        Ok(Self {
            connection,
            _writer_lock: writer_lock,
        })
    }

    pub fn latest(&self) -> Result<Option<ImportReceipt>, JournalError> {
        read_receipt(&self.connection, SCHEMA_VERSION)
    }

    pub fn begin(&mut self, identity: &ImportIdentity) -> Result<ActiveImport, JournalError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let generation = transaction.query_row(
            "INSERT INTO import_receipt(slot, generation, request_key, format, source_digest, status)
             VALUES (1, 1, ?1, ?2, ?3, 'running')
             ON CONFLICT(slot) DO UPDATE SET
                 generation = generation + 1, request_key = excluded.request_key,
                 format = excluded.format, source_digest = excluded.source_digest,
                 status = 'running', summary = NULL, summary_digest = NULL, failure_reason = NULL
             WHERE status != 'running' AND request_key != excluded.request_key
             RETURNING generation",
            params![identity.key.as_str(), format_name(identity.format), identity.source.to_string()],
            |row| row.get(0),
        ).optional()?.ok_or(JournalError::InvalidTransition)?;
        transaction.commit()?;
        Ok(ActiveImport {
            identity: identity.clone(),
            generation,
        })
    }

    /// Commit an outcome for the active generation. A failed write leaves the ticket available for retry.
    pub fn finish(
        &mut self,
        job: &ActiveImport,
        result: &ImportCompletion,
    ) -> Result<(), JournalError> {
        let (status, summary, failure_reason) = match result {
            ImportCompletion::Rejected => ("rejected", None, None),
            ImportCompletion::LowMemory => ("unavailable", None, Some("low_memory")),
            ImportCompletion::Unavailable => ("unavailable", None, None),
            ImportCompletion::Complete(report) => {
                if !report.matches(job.identity.format, job.identity.source) {
                    return Err(JournalError::InvalidRecord);
                }
                (
                    "complete",
                    Some(serde_json::to_vec(report).map_err(io::Error::other)?),
                    None,
                )
            }
        };
        let checksum = summary
            .as_ref()
            .map(|bytes| ArtifactId::of(bytes).to_string());
        let changed = self.connection.execute(
            "UPDATE import_receipt SET status = ?1, summary = ?2, summary_digest = ?3, failure_reason = ?4
             WHERE slot = 1 AND status = 'running' AND generation = ?5
               AND request_key = ?6 AND format = ?7 AND source_digest = ?8",
            params![
                status,
                summary,
                checksum,
                failure_reason,
                job.generation,
                job.identity.key.as_str(),
                format_name(job.identity.format),
                job.identity.source.to_string()
            ],
        )?;
        if changed != 1 {
            return Err(JournalError::InvalidTransition);
        }
        Ok(())
    }
}

pub(super) fn read_receipt(
    connection: &Connection,
    version: i64,
) -> Result<Option<ImportReceipt>, JournalError> {
    let reason = if version >= MEMORY_VERSION {
        "failure_reason"
    } else {
        "NULL"
    };
    let row = connection
        .query_row(
            &format!(
                "SELECT request_key, format, source_digest, status,
                    CASE WHEN length(summary) <= 65536 THEN summary END, summary_digest, {reason}
                 FROM import_receipt WHERE slot = 1"
            ),
            [],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<Vec<u8>>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                ))
            },
        )
        .optional()?;
    let Some((key, format, source, state, summary, checksum, reason)) = row else {
        return Ok(None);
    };
    let identity = ImportIdentity {
        key: RequestKey::parse(&key).ok_or(JournalError::InvalidRecord)?,
        format: match format.as_str() {
            "csv" => SalesFormat::Csv,
            "xlsx" => SalesFormat::Xlsx,
            _ => return Err(JournalError::InvalidRecord),
        },
        source: source.parse().map_err(|_| JournalError::InvalidRecord)?,
    };
    let status = match (
        state.as_str(),
        summary.as_deref(),
        checksum.as_deref(),
        reason.as_deref(),
    ) {
        ("running", None, None, None) => ImportStatus::Running,
        ("interrupted", None, None, None) => ImportStatus::Interrupted,
        ("rejected", None, None, None) => ImportStatus::Finished(ImportCompletion::Rejected),
        ("unavailable", None, None, None) => ImportStatus::Finished(ImportCompletion::Unavailable),
        ("unavailable", None, None, Some("low_memory")) => {
            ImportStatus::Finished(ImportCompletion::LowMemory)
        }
        ("complete", Some(bytes), Some(checksum), None)
            if ArtifactId::of(bytes).to_string() == checksum =>
        {
            let report = SalesSummary::parse(identity.format, identity.source, bytes)
                .map_err(|_| JournalError::InvalidRecord)?;
            ImportStatus::Finished(ImportCompletion::Complete(report))
        }
        _ => return Err(JournalError::InvalidRecord),
    };
    Ok(Some(ImportReceipt { identity, status }))
}

fn format_name(format: SalesFormat) -> &'static str {
    match format {
        SalesFormat::Csv => "csv",
        SalesFormat::Xlsx => "xlsx",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::{RunJournal, RunOutcome, backup::copy_state, history::RunHistory};
    use serde_json::json;

    fn identity(key: char, format: SalesFormat) -> ImportIdentity {
        ImportIdentity {
            key: RequestKey::parse(&key.to_string().repeat(32)).unwrap(),
            format,
            source: ArtifactId::of(b"sheet"),
        }
    }

    fn report(identity: &ImportIdentity) -> SalesSummary {
        let source = identity.source.to_string();
        let body = match identity.format {
            SalesFormat::Csv => json!({"source_sha256": source, "rows": 1, "currency": "MXN",
                "total": "-0.01", "source_lines": [2], "csv_contract": "synthetic-sales-csv-v1"}),
            SalesFormat::Xlsx => json!({"source_sha256": source, "rows": 1, "currency": "MXN",
                "total": "-0.01", "source_rows": [2], "worksheet": "Sales", "xlsx_contract": "synthetic-sales-xlsx-v1"}),
        };
        SalesSummary::parse(
            identity.format,
            identity.source,
            &serde_json::to_vec(&body).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn preserves_old_summaries_and_replays_low_memory_receipts_from_backup() {
        let root = tempfile::tempdir().unwrap();
        let backups = tempfile::tempdir().unwrap();
        let path = root.path().join("runs.sqlite3");
        let first = identity('a', SalesFormat::Csv);
        let second = identity('b', SalesFormat::Xlsx);
        let complete = ImportCompletion::Complete(report(&first));
        {
            let (_owner, mut imports) = RunJournal::open_with_imports(&path).unwrap();
            let job = imports.begin(&first).unwrap();
            imports.finish(&job, &complete).unwrap();
        }
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "ALTER TABLE import_receipt DROP COLUMN failure_reason; PRAGMA user_version = 8;",
            )
            .unwrap();

        let old_copy = copy_state(root.path(), backups.path()).unwrap();
        {
            let (_owner, mut imports) =
                RunJournal::open_with_imports(&old_copy.join("runs.sqlite3")).unwrap();
            assert_eq!(
                imports.latest().unwrap().unwrap().status,
                ImportStatus::Finished(complete),
            );
            let job = imports.begin(&second).unwrap();
            imports.finish(&job, &ImportCompletion::LowMemory).unwrap();
        }

        let current_copy = copy_state(&old_copy, backups.path()).unwrap();
        let (_owner, mut imports) =
            RunJournal::open_with_imports(&current_copy.join("runs.sqlite3")).unwrap();
        assert_eq!(
            imports.latest().unwrap().unwrap(),
            ImportReceipt {
                identity: second,
                status: ImportStatus::Finished(ImportCompletion::LowMemory)
            },
        );
        let job = imports.begin(&first).unwrap();
        assert_eq!(
            imports.latest().unwrap().unwrap().status,
            ImportStatus::Running
        );
        imports
            .finish(&job, &ImportCompletion::Complete(report(&first)))
            .unwrap();
        assert_eq!(
            imports.latest().unwrap().unwrap().status,
            ImportStatus::Finished(ImportCompletion::Complete(report(&first))),
        );
    }

    #[test]
    fn fences_interrupted_work_and_restores_the_latest_verified_summary() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("runs.sqlite3");
        let (writer, mut imports) = RunJournal::open_with_imports(&path).unwrap();
        let first = identity('a', SalesFormat::Csv);
        let stale = imports.begin(&first).unwrap();
        let second = identity('b', SalesFormat::Xlsx);
        assert_eq!(
            imports.latest().unwrap().unwrap().status,
            ImportStatus::Running
        );
        assert!(matches!(
            imports.begin(&second),
            Err(JournalError::InvalidTransition)
        ));
        drop(writer);
        assert!(matches!(
            RunJournal::open(&path),
            Err(JournalError::WriterActive)
        ));
        drop(imports);

        let (writer, mut imports) = RunJournal::open_with_imports(&path).unwrap();
        assert_eq!(
            imports.latest().unwrap().unwrap().status,
            ImportStatus::Interrupted
        );
        assert!(imports.begin(&first).is_err());
        let active = imports.begin(&second).unwrap();
        assert!(matches!(
            imports.finish(&stale, &ImportCompletion::Rejected),
            Err(JournalError::InvalidTransition)
        ));
        imports
            .finish(&active, &ImportCompletion::Complete(report(&second)))
            .unwrap();
        drop((writer, imports));

        let (_, imports) = RunJournal::open_with_imports(&path).unwrap();
        assert_eq!(
            imports.latest().unwrap(),
            Some(ImportReceipt {
                status: ImportStatus::Finished(ImportCompletion::Complete(report(&second))),
                identity: second,
            })
        );
    }

    #[test]
    fn a_full_journal_can_commit_the_same_import_after_storage_recovers() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("runs.sqlite3");
        let (_, mut imports) = RunJournal::open_with_imports(&path).unwrap();
        let input = identity('a', SalesFormat::Csv);
        let outcome = ImportCompletion::Complete(report(&input));
        let job = imports.begin(&input).unwrap();
        imports.connection.execute_batch(
            "CREATE TABLE padding (bytes BLOB);
             CREATE TRIGGER grow_on_summary BEFORE UPDATE ON import_receipt WHEN NEW.status = 'complete'
             BEGIN INSERT INTO padding VALUES (zeroblob(131072)); END;",
        ).unwrap();
        let pages: i64 = imports
            .connection
            .pragma_query_value(None, "page_count", |row| row.get(0))
            .unwrap();
        imports
            .connection
            .pragma_update(None, "max_page_count", pages)
            .unwrap();
        let error = imports.finish(&job, &outcome).unwrap_err();
        assert!(error.is_storage_exhausted(), "{error}");
        assert_eq!(
            imports.latest().unwrap(),
            Some(ImportReceipt {
                identity: input.clone(),
                status: ImportStatus::Running
            })
        );
        assert!(matches!(
            imports.begin(&identity('b', SalesFormat::Csv)),
            Err(JournalError::InvalidTransition)
        ));

        imports
            .connection
            .execute_batch("DROP TRIGGER grow_on_summary")
            .unwrap();
        imports.finish(&job, &outcome).unwrap();
        assert!(matches!(
            imports.finish(&job, &outcome),
            Err(JournalError::InvalidTransition)
        ));
        drop(imports);
        let (_, restored) = RunJournal::open_with_imports(&path).unwrap();
        assert_eq!(
            restored.latest().unwrap(),
            Some(ImportReceipt {
                identity: input,
                status: ImportStatus::Finished(outcome)
            })
        );
    }

    #[test]
    fn upgrades_schema_five_and_replays_committed_failures() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("runs.sqlite3");
        RunJournal::open(&path)
            .unwrap()
            .begin("sales", b"plan")
            .unwrap()
            .finish(RunOutcome::Failed)
            .unwrap();
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "DROP INDEX one_demo_retry; ALTER TABLE demo_jobs DROP COLUMN retry_of;
                 DROP TABLE run_leases; DROP TABLE import_receipt; PRAGMA user_version = 5;",
            )
            .unwrap();
        assert_eq!(RunHistory::open(&path).unwrap().recent().unwrap().len(), 1);
        let (_, mut imports) = RunJournal::open_with_imports(&path).unwrap();
        assert!(imports.latest().unwrap().is_none());
        for (key, outcome) in [
            ('c', ImportCompletion::Rejected),
            ('d', ImportCompletion::Unavailable),
        ] {
            let job = imports.begin(&identity(key, SalesFormat::Csv)).unwrap();
            imports.finish(&job, &outcome).unwrap();
            assert_eq!(
                imports.latest().unwrap().unwrap().status,
                ImportStatus::Finished(outcome)
            );
        }
    }

    #[test]
    fn refuses_wrong_provenance_before_recording_a_result() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("runs.sqlite3");
        let (_, mut imports) = RunJournal::open_with_imports(&path).unwrap();
        let csv = identity('c', SalesFormat::Csv);
        let mut other = csv.clone();
        other.source = ArtifactId::of(b"other file");
        let job = imports.begin(&csv).unwrap();
        assert!(matches!(
            imports.finish(&job, &ImportCompletion::Complete(report(&other))),
            Err(JournalError::InvalidRecord)
        ));
        drop(imports);
        let (_, mut imports) = RunJournal::open_with_imports(&path).unwrap();
        let newer = identity('d', SalesFormat::Csv);
        let job = imports.begin(&newer).unwrap();
        imports
            .finish(&job, &ImportCompletion::Complete(report(&newer)))
            .unwrap();
        assert_eq!(imports.latest().unwrap().unwrap().identity, newer);
    }

    #[test]
    fn backup_checks_retained_summaries_before_installing_the_copy() {
        use crate::journal::backup::copy_state;

        let state = tempfile::tempdir().unwrap();
        let backups = tempfile::tempdir().unwrap();
        let path = state.path().join("runs.sqlite3");
        let (_, mut imports) = RunJournal::open_with_imports(&path).unwrap();
        let identity = identity('a', SalesFormat::Csv);
        let active = imports.begin(&identity).unwrap();
        imports
            .finish(&active, &ImportCompletion::Complete(report(&identity)))
            .unwrap();
        let expected = imports.latest().unwrap();
        assert!(matches!(
            copy_state(state.path(), backups.path()),
            Err(JournalError::WriterActive)
        ));
        drop(imports);

        let copy = copy_state(state.path(), backups.path()).unwrap();
        let (_, restored) = RunJournal::open_with_imports(&copy.join("runs.sqlite3")).unwrap();
        assert_eq!(restored.latest().unwrap(), expected);

        let database = Connection::open(&path).unwrap();
        for checksum in [ArtifactId::of(b"other"), ArtifactId::of(b"{}")] {
            database
                .execute(
                    "UPDATE import_receipt SET summary = ?1, summary_digest = ?2",
                    params![b"{}".as_slice(), checksum.to_string()],
                )
                .unwrap();
            assert!(matches!(
                RunJournal::open_with_imports(&path),
                Err(JournalError::InvalidRecord)
            ));
            assert!(matches!(
                copy_state(state.path(), backups.path()),
                Err(JournalError::InvalidRecord)
            ));
            assert_eq!(std::fs::read_dir(backups.path()).unwrap().count(), 1);
        }
    }
}
