use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::{Library, LibraryError, TaskRun, Work, compiled, event, get_run, labels, open_control};
use crate::artifact::{ArtifactId, ArtifactStore};
use crate::journal::JournalError;
use crate::journal::task_watch::{WatchJob, check_watch};
use crate::oouu::InputFile;
use crate::sales_summary::MAX_SNAPSHOT_BYTES;

pub struct FileSelection<'a> {
    pub run: i64,
    pub port: &'a str,
    pub label: &'a str,
    pub bytes: &'a [u8],
    pub remember: bool,
}

impl Library {
    pub fn attach_file(
        &self,
        selection: FileSelection<'_>,
        store: &ArtifactStore,
        now: i64,
    ) -> Result<(), LibraryError> {
        self.attach_with_grant(selection, store, now, None)
    }

    pub fn attach_watched_file(
        &self,
        job: &WatchJob,
        label: &str,
        bytes: &[u8],
        store: &ArtifactStore,
        now: i64,
    ) -> Result<(), LibraryError> {
        self.attach_with_grant(
            FileSelection {
                run: job.run,
                port: &job.port,
                label,
                bytes,
                remember: false,
            },
            store,
            now,
            Some(job),
        )
    }

    fn attach_with_grant(
        &self,
        selection: FileSelection<'_>,
        store: &ArtifactStore,
        now: i64,
        grant: Option<&WatchJob>,
    ) -> Result<(), LibraryError> {
        let FileSelection {
            run,
            port,
            label,
            bytes,
            remember,
        } = selection;
        if label.is_empty()
            || label.len() > 180
            || label.contains(['/', '\\'])
            || label.chars().any(char::is_control)
            || bytes.is_empty()
            || bytes.len() > MAX_SNAPSHOT_BYTES
        {
            return Err(LibraryError::Invalid(
                "Choose a named file up to 1 MiB.".into(),
            ));
        }
        let mut connection = open_control(&self.path)?;
        let task = get_run(&connection, run)?;
        let plan = compiled(&task.source)?;
        let input = plan
            .graph()
            .inputs
            .iter()
            .find(|input| input.name == port)
            .ok_or_else(|| {
                LibraryError::Invalid("Choose a file for one of this task's inputs.".into())
            })?;
        let suffix = input.kind.suffix().ok_or(JournalError::InvalidRecord)?;
        if !label.to_ascii_lowercase().ends_with(suffix) {
            return Err(LibraryError::Invalid(format!(
                "Choose a {suffix} file for {port}."
            )));
        }
        let digest = ArtifactId::of(bytes);
        if already_attached(&connection, run, port, digest)? {
            return Ok(());
        }
        if task.state != "waiting" {
            return Err(LibraryError::Conflict);
        }
        store.publish(bytes).map_err(JournalError::from)?;
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(job) = grant {
            check_watch(&write, job)?;
        }
        if already_attached(&write, run, port, digest)? {
            return Ok(());
        }
        let task = get_run(&write, run)?;
        if task.state != "waiting" {
            return Err(LibraryError::Conflict);
        }
        write.execute(
            "INSERT INTO task_run_files(run_id, port, label, digest) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(run_id, port) DO UPDATE SET label = excluded.label, digest = excluded.digest",
            params![run, port, label, digest.to_string()],
        )?;
        if remember {
            write.execute(
                "INSERT INTO task_saved_files(task_id, revision, port, label, digest) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(task_id, revision, port) DO UPDATE SET label = excluded.label, digest = excluded.digest",
                params![task.task_id, task.revision, port, label, digest.to_string()],
            )?;
        }
        event(&write, run, now, &format!("Selected {label} for {port}."))?;
        ready(&write, &task, now)?;
        write.commit()?;
        Ok(())
    }

    pub fn claim_run(&self, store: &ArtifactStore, now: i64) -> Result<Option<Work>, LibraryError> {
        let mut connection = open_control(&self.path)?;
        let ready = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM task_runs WHERE state = 'queued')",
            [],
            |row| row.get::<_, bool>(0),
        )?;
        if !ready {
            return Ok(None);
        }
        let write = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(id) = write
            .query_row(
                "SELECT id FROM task_runs WHERE state = 'queued' ORDER BY id LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?
        else {
            return Ok(None);
        };
        let run = get_run(&write, id)?;
        let sources = readable_files(&write, id)?;
        write.execute("UPDATE task_runs SET state = 'running' WHERE id = ?1", [id])?;
        event(&write, id, now, "Started working on the selected files.")?;
        write.commit()?;
        let admitted = prepare(&run, &sources, store);
        match admitted {
            Ok(admitted) => Ok(Some(Work { id, admitted })),
            Err(_) => {
                self.finish_run(
                    id,
                    Err("Could not read the saved files. Choose the files again in a new run."),
                    now,
                )?;
                Ok(None)
            }
        }
    }
}

fn already_attached(
    connection: &Connection,
    run: i64,
    port: &str,
    digest: ArtifactId,
) -> Result<bool, LibraryError> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM task_run_files WHERE run_id = ?1 AND port = ?2 AND digest = ?3)",
        params![run, port, digest.to_string()], |row| row.get(0),
    )?)
}

fn prepare(
    run: &TaskRun,
    sources: &BTreeMap<String, String>,
    store: &ArtifactStore,
) -> Result<crate::oouu::Admitted, LibraryError> {
    let workflow = compiled(&run.source)?;
    let mut files = BTreeMap::new();
    for input in &workflow.graph().inputs {
        let digest = sources
            .get(&input.name)
            .and_then(|value| value.parse().ok())
            .ok_or(JournalError::InvalidRecord)?;
        let bytes = store.read(digest).map_err(JournalError::from)?;
        let file = InputFile::new(input.kind, bytes).map_err(|_| JournalError::InvalidRecord)?;
        files.insert(input.name.clone(), file);
    }
    workflow
        .admit(files)
        .map_err(|_| JournalError::InvalidRecord.into())
}

pub(super) fn attach_saved(
    connection: &Connection,
    run: i64,
    task: i64,
    revision: i64,
    now: i64,
) -> Result<(), LibraryError> {
    connection.execute(
        "INSERT INTO task_run_files(run_id, port, label, digest)
         SELECT ?1, port, label, digest FROM task_saved_files
         WHERE task_id = ?2 AND revision = ?3 AND NOT EXISTS(
           SELECT 1 FROM task_watch WHERE task_id = ?2 AND revision = ?3 AND port = task_saved_files.port)",
        params![run, task, revision],
    )?;
    for (port, label) in labels(connection, run)? {
        event(connection, run, now, &format!("Reused {label} for {port}."))?;
    }
    ready(connection, &get_run(connection, run)?, now)
}

fn ready(connection: &Connection, run: &TaskRun, now: i64) -> Result<(), LibraryError> {
    let plan = compiled(&run.source)?;
    let attached = labels(connection, run.id)?;
    if plan
        .graph()
        .inputs
        .iter()
        .all(|input| attached.contains_key(&input.name))
    {
        connection.execute(
            "UPDATE task_runs SET state = 'queued' WHERE id = ?1 AND state = 'waiting'",
            [run.id],
        )?;
        event(connection, run.id, now, "All files are ready.")?;
    } else if attached.is_empty() {
        event(connection, run.id, now, "Waiting for a file.")?;
    }
    Ok(())
}

fn readable_files(
    connection: &Connection,
    run: i64,
) -> Result<BTreeMap<String, String>, LibraryError> {
    file_fields(
        connection,
        run,
        "SELECT port, digest FROM task_run_files WHERE run_id = ?1",
    )
}

fn file_fields(
    connection: &Connection,
    run: i64,
    sql: &str,
) -> Result<BTreeMap<String, String>, LibraryError> {
    let mut statement = connection.prepare(sql)?;
    Ok(statement
        .query_map([run], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<BTreeMap<_, _>>>()?)
}

#[test]
fn freezes_selected_bytes_and_reuses_them_only_for_the_saved_revision() {
    use crate::journal::{RunJournal, library::Definition, queue::RequestKey};
    let root = tempfile::tempdir().unwrap();
    let db = root.path().join("runs.sqlite3");
    let owner = RunJournal::open(&db).unwrap();
    let library = Library::new(&db);
    let snapshots = ArtifactStore::open_snapshots(root.path()).unwrap();
    let output = ArtifactStore::open(root.path()).unwrap();
    let definition = Definition {
        title: "Weekly sales".into(),
        description: "".into(),
        tags: vec!["Sales".into()],
        source: include_str!("../../../../../examples/oouu/sales-to-email.oouu").into(),
    };
    let task = library.create(definition.clone(), false).unwrap();
    let key = |index| RequestKey::parse(&format!("{index:032x}")).unwrap();
    let run = library.start_run(task.id, &key(1), 1).unwrap();
    assert!(library.claim_run(&snapshots, 2).unwrap().is_none());
    let bytes = include_bytes!("../../../../../examples/sales-previous.fixture.csv");
    let file = |label| FileSelection {
        run,
        port: "orders",
        label,
        bytes,
        remember: true,
    };
    assert!(
        library
            .attach_file(file("../orders.csv"), &snapshots, 3)
            .is_err()
    );
    assert!(
        library
            .attach_file(file("orders.xlsx"), &snapshots, 3)
            .is_err()
    );
    library
        .attach_file(file("orders.csv"), &snapshots, 3)
        .unwrap();
    library
        .attach_file(file("orders.csv"), &snapshots, 3)
        .unwrap();
    let work = library.claim_run(&snapshots, 4).unwrap().unwrap();
    let results = work
        .admitted
        .execute(
            |_| unreachable!(),
            |_, label| library.log_step(run, label, 4).unwrap(),
        )
        .unwrap();
    let saved = output
        .publish(&serde_json::to_vec(&results).unwrap())
        .unwrap();
    library.finish_run(run, Ok(saved.id), 5).unwrap();
    assert_eq!(library.details(run, &output).unwrap().results, results);
    let second = library.start_run(task.id, &key(2), 6).unwrap();
    assert!(library.details(second, &output).unwrap().needs.is_empty());
    assert!(library.claim_run(&snapshots, 7).unwrap().is_some());
    drop(owner);
    let _owner = RunJournal::open(&db).unwrap();
    library.recover_task_runs(8).unwrap();
    assert_eq!(
        library.details(second, &output).unwrap().run.state,
        "interrupted"
    );
    library.update(task.id, task.revision, definition).unwrap();
    let third = library.start_run(task.id, &key(3), 9).unwrap();
    assert_eq!(library.details(third, &output).unwrap().needs.len(), 1);
}
