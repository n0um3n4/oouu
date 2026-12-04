//! Durable requests for the allowlisted bundled workflows.

use std::path::Path;

use rusqlite::{OptionalExtension, TransactionBehavior, params};

use crate::demos::Demo;
use crate::journal::{JournalError, SCHEMA_VERSION, insert_run, open_control};

const QUEUE_LIMIT: i64 = 16;

pub struct RequestKey(String);

impl RequestKey {
    pub fn parse(text: &str) -> Option<Self> {
        (text.len() == 32
            && text
                .bytes()
                .all(|digit| digit.is_ascii_digit() || (b'a'..=b'f').contains(&digit)))
        .then(|| Self(text.to_owned()))
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum Enqueue {
    Accepted(i64),
    Conflict,
    Full,
}

/// A repeat of an accepted request returns its original run ID.
pub fn enqueue(path: &Path, demo: Demo, key: &RequestKey) -> Result<Enqueue, JournalError> {
    let mut connection = open_control(path)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version != SCHEMA_VERSION {
        return Err(JournalError::UnsupportedSchema(version));
    }
    let existing: Option<(i64, String)> = transaction
        .query_row(
            "SELECT runs.id, runs.workflow_id FROM demo_jobs
         JOIN runs ON runs.id = demo_jobs.run_id WHERE demo_jobs.request_key = ?1",
            [&key.0],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((id, workflow)) = existing {
        return Ok(if workflow == demo.id {
            Enqueue::Accepted(id)
        } else {
            Enqueue::Conflict
        });
    }
    let pending: i64 = transaction.query_row(
        "SELECT count(*) FROM demo_jobs WHERE claimed = 0",
        [],
        |row| row.get(0),
    )?;
    if pending >= QUEUE_LIMIT {
        return Ok(Enqueue::Full);
    }
    let id = insert_run(&transaction, demo.id, &demo.fingerprint(), "queued")?;
    transaction.execute(
        "INSERT INTO demo_jobs(run_id, request_key) VALUES (?1, ?2)",
        params![id, key.0],
    )?;
    transaction.commit()?;
    Ok(Enqueue::Accepted(id))
}
