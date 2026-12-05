//! Copy preview state into a fresh directory for backup or recovery.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::{
    Connection, OpenFlags,
    backup::{Backup, StepResult},
};

use crate::artifact::{ArtifactId, ArtifactStore};
use crate::journal::{BUSY_TIMEOUT, JournalError, SCHEMA_VERSION, lock_writer};
use crate::journal::{imports, task_runs, task_schedules, task_watch};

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

        if version >= task_schedules::VERSION {
            copied.execute("UPDATE task_schedules SET next_at = NULL", [])?;
        }
        if version >= task_watch::VERSION {
            copied.execute("UPDATE folder_grant SET connected = 0", [])?;
        }
        let saved = ArtifactStore::open(output.path())?;
        if version >= task_runs::VERSION {
            copy_task_artifacts(&copied, source, output.path())?;
        }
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

fn copy_task_artifacts(
    journal: &Connection,
    source: &Path,
    destination: &Path,
) -> Result<(), JournalError> {
    let outputs = ArtifactStore::open_task_results(source)?;
    let copied_outputs = ArtifactStore::open_task_results(destination)?;
    let mut results =
        journal.prepare("SELECT DISTINCT result FROM task_runs WHERE state = 'finished'")?;
    for row in results.query_map([], |row| row.get::<_, String>(0))? {
        copied_outputs.publish(&outputs.read(row?.parse()?)?)?;
    }
    let mut inputs = journal
        .prepare("SELECT digest FROM task_run_files UNION SELECT digest FROM task_saved_files")?;
    let mut rows = inputs.query([])?;
    if let Some(first) = rows.next()? {
        let saved = ArtifactStore::open_existing_snapshots(source)?;
        let copies = ArtifactStore::open_snapshots(destination)?;
        copies.publish(&saved.read(first.get::<_, String>(0)?.parse()?)?)?;
        while let Some(row) = rows.next()? {
            copies.publish(&saved.read(row.get::<_, String>(0)?.parse()?)?)?;
        }
    }
    Ok(())
}

#[test]
fn backup_copies_task_results_and_pauses_automatic_file_access() {
    use crate::journal::{
        RunJournal,
        library::{Definition, Library},
        queue::RequestKey,
        task_runs::FileSelection,
    };
    use crate::schedule::{Repeat, ScheduleRule};
    let installed = tempfile::tempdir().unwrap();
    let root = installed.path();
    let path = root.join("runs.sqlite3");
    let _owner = RunJournal::open(&path).unwrap();
    let library = Library::new(&path);
    let task = library
        .create(
            Definition {
                title: "Weekly sales".into(),
                description: "".into(),
                tags: vec![],
                source: include_str!("../../../../examples/oouu/sales-to-email.oouu").into(),
            },
            false,
        )
        .unwrap();
    let rule = ScheduleRule {
        repeat: Repeat::Daily,
        time: "08:00".into(),
        zone: "UTC".into(),
    };
    library
        .set_task_schedule(task.id, task.revision, &rule, 0)
        .unwrap();
    library.connect_folder("12:34").unwrap();
    let run = library
        .start_run(
            task.id,
            &RequestKey::parse("00000000000000000000000000000000").unwrap(),
            1,
        )
        .unwrap();
    let sources = ArtifactStore::open_snapshots(root).unwrap();
    let results = ArtifactStore::open_task_results(root).unwrap();
    library
        .attach_file(
            FileSelection {
                run,
                port: "orders",
                label: "sample.csv",
                bytes: include_bytes!("../../../../examples/sales-previous.fixture.csv"),
                remember: true,
            },
            &sources,
            2,
        )
        .unwrap();
    let work = library.claim_run(&sources, 2).unwrap().unwrap();
    let mut values = work
        .admitted
        .execute(|_| unreachable!(), |_, _| true)
        .unwrap();
    values[0]
        .text
        .push_str(&"Synthetic source row\n".repeat(4_000));
    let saved = results
        .publish(&serde_json::to_vec(&values).unwrap())
        .unwrap();
    library.finish_run(run, Ok(saved.id), 3).unwrap();
    drop(_owner);
    let backups = tempfile::tempdir().unwrap();
    let destination = copy_state(root, backups.path()).unwrap();
    let copy = Library::new(&destination.join("runs.sqlite3"));
    assert_eq!(
        copy.details(
            run,
            &ArtifactStore::open_task_results(&destination).unwrap()
        )
        .unwrap()
        .results,
        values
    );
    assert!(
        copy.task_schedule(task.id)
            .unwrap()
            .unwrap()
            .next_at
            .is_none()
    );
    assert!(copy.folder_grant().unwrap().is_none());
    let again = copy
        .start_run(
            task.id,
            &RequestKey::parse("00000000000000000000000000000001").unwrap(),
            4,
        )
        .unwrap();
    assert!(
        copy.claim_run(
            &ArtifactStore::open_existing_snapshots(&destination).unwrap(),
            4
        )
        .unwrap()
        .is_some()
    );
    assert_eq!(copy.recent_runs(i64::MAX).unwrap()[0].id, again);
}
