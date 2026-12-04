//! Copy preview state into a fresh directory for backup or recovery.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::{
    Connection, OpenFlags,
    backup::{Backup, StepResult},
};

use crate::artifact::{ArtifactId, ArtifactStore};
use crate::journal::imports;
use crate::journal::{BUSY_TIMEOUT, JournalError, SCHEMA_VERSION, lock_writer};

/// Capture the committed journal and its verified artifacts while the writer is stopped.
pub fn copy_state(source: &Path, output_parent: &Path) -> Result<PathBuf, JournalError> {
    let artifacts = ArtifactStore::open(source)?;
    let database = source.join("runs.sqlite3");
    let journal = Connection::open_with_flags(
        &database,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    journal.busy_timeout(BUSY_TIMEOUT)?;
    let _writer_lock = lock_writer(&database)?;

    let version = journal.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if !(1..=SCHEMA_VERSION).contains(&version) {
        return Err(JournalError::UnsupportedSchema(version));
    }

    let parent = output_parent.canonicalize()?;
    let mut builder = tempfile::Builder::new();
    builder.prefix("oouu-state-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let output = builder.tempdir_in(&parent)?;
    let staged = tempfile::NamedTempFile::new_in(output.path())?;

    {
        let mut copied = Connection::open(staged.path())?;
        if Backup::new(&journal, &mut copied)?.step(-1)? != StepResult::Done {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "SQLite state copy could not finish",
            )
            .into());
        }
        if copied.query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0))? != "ok"
            || copied.prepare("PRAGMA foreign_key_check")?.exists([])?
        {
            return Err(JournalError::InvalidRecord);
        }
        if version >= imports::VERSION {
            imports::read_receipt(&copied, version)?;
        }

        let saved = ArtifactStore::open(output.path())?;
        let mut references = copied.prepare(
            "SELECT artifact_id FROM runs WHERE state = 'succeeded'
             UNION SELECT artifact_id FROM run_events WHERE state = 'succeeded'",
        )?;
        let mut references = references.query([])?;
        while let Some(reference) = references.next()? {
            let id = reference.get::<_, String>(0)?.parse::<ArtifactId>()?;
            saved.publish(&artifacts.read(id)?)?;
        }
    }

    // The copied directory becomes usable by the preview only after every referenced blob is durable.
    staged.as_file().sync_all()?;
    staged
        .persist_noclobber(output.path().join("runs.sqlite3"))
        .map_err(|failure| failure.error)?;
    File::open(output.path())?.sync_all()?;
    File::open(parent)?.sync_all()?;
    Ok(output.keep())
}
