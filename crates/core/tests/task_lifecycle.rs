use std::path::PathBuf;

use oouu_core::artifact::ArtifactStore;
use oouu_core::journal::RunJournal;
use oouu_core::journal::library::{Definition, Item, Library, LibraryError};
use oouu_core::journal::queue::RequestKey;
use oouu_core::journal::task_runs::FileSelection;
use oouu_core::schedule::{Repeat, ScheduleRule};

const SOURCE: &str = include_str!("../../../examples/oouu/sales-to-email.oouu");
const SALES: &[u8] = include_bytes!("../../../examples/sales-previous.fixture.csv");

struct TestState {
    _directory: tempfile::TempDir,
    _owner: RunJournal,
    path: PathBuf,
    library: Library,
    snapshots: ArtifactStore,
    results: ArtifactStore,
}

impl TestState {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("runs.sqlite3");
        Self {
            _owner: RunJournal::open(&path).unwrap(),
            library: Library::new(&path),
            snapshots: ArtifactStore::open_snapshots(directory.path()).unwrap(),
            results: ArtifactStore::open(directory.path()).unwrap(),
            path,
            _directory: directory,
        }
    }

    fn task(&self) -> Item {
        self.library.create(definition(), false).unwrap()
    }

    fn attach(
        &self,
        run: i64,
        port: &str,
        label: &str,
        bytes: &[u8],
        remember: bool,
    ) -> Result<(), LibraryError> {
        self.library.attach_file(
            FileSelection {
                run,
                port,
                label,
                bytes,
                remember,
            },
            &self.snapshots,
            8,
        )
    }
}

fn definition() -> Definition {
    Definition {
        title: "Weekly sales".into(),
        description: "Summarize this week".into(),
        tags: vec!["Weekly".into()],
        source: SOURCE.into(),
    }
}

fn key(n: u32) -> RequestKey {
    RequestKey::parse(&format!("{n:032x}")).unwrap()
}

fn schedule() -> ScheduleRule {
    ScheduleRule {
        repeat: Repeat::Daily,
        time: "08:00".into(),
        zone: "UTC".into(),
    }
}

#[test]
fn preserves_preview_tasks_and_open_runs_during_candidate_migration() {
    for old in [15, 16] {
        let state = TestState::new();
        let task = state.task();
        let run = state.library.start_run(task.id, &key(1), 1).unwrap();
        drop(state._owner);
        {
            let previous = rusqlite::Connection::open(&state.path).unwrap();
            previous
                .execute_batch("DROP TABLE task_dates; DROP INDEX finished_run_revision;")
                .unwrap();
            if old == 15 {
                previous.execute_batch("DROP TABLE task_reviews;").unwrap();
            }
            previous.pragma_update(None, "user_version", old).unwrap();
        }
        let _current = RunJournal::open(&state.path).unwrap();
        let today = state.library.today().unwrap();
        assert_eq!(today.waiting[0].id, run);
        assert_eq!(
            state.library.get(task.id).unwrap().definition.source,
            task.definition.source
        );
        assert!(today.dates.is_empty());
    }
}

#[test]
fn reviews_a_date_once_and_keeps_a_changed_deadline_open() {
    use oouu_core::oouu::DueDate;

    let state = TestState::new();
    let library = &state.library;
    let task = state.task();
    let result = state.results.publish(b"[]").unwrap().id;
    let finish = |number, on: &str| {
        let run = library.start_run(task.id, &key(number), 1).unwrap();
        state
            .attach(run, "orders", "week.csv", SALES, false)
            .unwrap();
        assert!(library.claim_run(&state.snapshots, 2).unwrap().is_some());
        library
            .finish_with_dates(
                run,
                Ok(result),
                &[DueDate {
                    label: "Return the form".into(),
                    on: on.into(),
                }],
                3,
            )
            .unwrap();
        run
    };
    let first = finish(23, "2026-12-11");
    let dates = library.today().unwrap().dates;
    assert_eq!(dates[0].run_id, first);
    assert_eq!(dates[0].on, "2026-12-11");
    library.mark_date_done(dates[0].id, 4).unwrap();
    library.mark_date_done(dates[0].id, 5).unwrap();
    assert!(library.today().unwrap().dates.is_empty());
    finish(24, "2026-12-11");
    assert!(library.today().unwrap().dates.is_empty());
    let changed = finish(25, "2026-12-18");
    assert_eq!(library.today().unwrap().dates[0].run_id, changed);
    assert_eq!(
        library
            .details(first, &state.results)
            .unwrap()
            .events
            .iter()
            .filter(|event| event.message == "You marked a date as done.")
            .count(),
        1
    );
}

#[test]
fn compares_only_readable_verified_results_from_the_same_revision() {
    use oouu_core::artifact::ArtifactId;
    use oouu_core::journal::task_runs::Comparison;

    let state = TestState::new();
    let library = &state.library;
    let task = library
        .create(
            Definition {
                source: include_str!("../../../examples/oouu/check-spending.oouu").into(),
                ..definition()
            },
            false,
        )
        .unwrap();
    let statement = include_bytes!("../../../examples/spending.fixture.csv");
    let run = |number, saved| {
        let run = library
            .start_run(task.id, &key(number), i64::from(number))
            .unwrap();
        state
            .attach(run, "statement", "example.csv", statement, false)
            .unwrap();
        let outputs = library
            .claim_run(&state.snapshots, 8)
            .unwrap()
            .unwrap()
            .admitted
            .execute(|_| unreachable!(), |_, _| true)
            .unwrap();
        let artifact = if saved {
            state
                .results
                .publish(&serde_json::to_vec(&outputs).unwrap())
                .unwrap()
                .id
        } else {
            ArtifactId::of(b"synthetic missing result")
        };
        library.finish_run(run, Ok(artifact), 9).unwrap();
        run
    };
    let first = run(1, true);
    assert!(
        library
            .details(first, &state.results)
            .unwrap()
            .comparison
            .is_none()
    );
    let second = run(2, true);
    assert!(
        matches!(library.details(second, &state.results).unwrap().comparison,
        Some(Comparison::Ready { previous_run, updates, remaining: 0 }) if previous_run == first && updates.is_empty())
    );
    let unavailable = run(3, false);
    let latest = run(4, true);
    assert!(
        matches!(library.details(latest, &state.results).unwrap().comparison,
        Some(Comparison::Unavailable { previous_run }) if previous_run == unavailable)
    );
}

#[test]
fn today_keeps_schedules_waiting_files_and_review_status_separate() {
    let state = TestState::new();
    let library = &state.library;
    let task = state.task();
    let next = library
        .set_task_schedule(task.id, task.revision, &schedule(), 0)
        .unwrap()[0];
    let run = library.start_run(task.id, &key(19), 1).unwrap();
    let today = library.today().unwrap();
    assert_eq!(today.upcoming[0].next_at, next);
    assert_eq!(today.waiting[0].id, run);
    assert!(today.review.is_empty());
    assert!(matches!(
        library.mark_reviewed(run, 1),
        Err(LibraryError::Invalid(_))
    ));
    assert!(matches!(
        library.mark_reviewed(i64::MAX, 1),
        Err(LibraryError::Missing)
    ));

    state
        .attach(run, "orders", "sales.csv", SALES, false)
        .unwrap();
    assert!(library.claim_run(&state.snapshots, 2).unwrap().is_some());
    library
        .finish_run(run, Err("Try the file again."), 3)
        .unwrap();
    assert_eq!(library.today().unwrap().review[0].id, run);
    library.mark_reviewed(run, 4).unwrap();
    library.mark_reviewed(run, 5).unwrap();
    let reopened = Library::new(&state.path);
    assert!(reopened.today().unwrap().review.is_empty());
    let detail = reopened.details(run, &state.results).unwrap();
    assert_eq!(
        detail
            .events
            .iter()
            .filter(|event| event.message == "You marked this run as reviewed.")
            .count(),
        1
    );
    library.pause_task_schedule(task.id).unwrap();
    assert!(reopened.today().unwrap().upcoming.is_empty());
}

#[test]
fn validates_names_tags_authority_and_library_limits() {
    let state = TestState::new();
    let library = &state.library;
    for value in [
        Definition {
            title: "s".repeat(161),
            ..definition()
        },
        Definition {
            title: "sales\nweek".into(),
            ..definition()
        },
        Definition {
            description: "x".repeat(513),
            ..definition()
        },
        Definition {
            tags: vec!["tag".into(); 13],
            ..definition()
        },
        Definition {
            tags: vec!["x".repeat(49)],
            ..definition()
        },
        Definition {
            tags: vec!["tag\nname".into()],
            ..definition()
        },
    ] {
        assert!(matches!(
            library.create(value, false),
            Err(LibraryError::Invalid(_))
        ));
    }
    let template = library.create(definition(), true).unwrap();
    assert!(matches!(
        library.start_run(template.id, &key(1), 0),
        Err(LibraryError::Conflict)
    ));
    assert!(
        library
            .set_task_schedule(template.id, template.revision, &schedule(), 0)
            .is_err()
    );
    let task = state.task();
    let other = state.task();
    let run = library.start_run(task.id, &key(2), 0).unwrap();
    assert!(matches!(
        library.start_run(other.id, &key(2), 0),
        Err(LibraryError::Conflict)
    ));
    assert!(matches!(
        library.start_run(task.id, &key(3), 0),
        Err(LibraryError::Conflict)
    ));
    assert!(library.delete_finished_run(run).is_err());
    library.cancel_run(run, 0).unwrap();
    library.archive(task.id).unwrap();
    assert!(library.start_run(task.id, &key(4), 0).is_err());
    assert!(matches!(
        library.resume_task_schedule(task.id, 0),
        Err(LibraryError::Conflict)
    ));
    assert!(library.pause_task_schedule(other.id).is_err());
    assert!(library.resume_task_schedule(other.id, 0).is_err());
    assert!(
        library
            .set_task_schedule(other.id, 999, &schedule(), 0)
            .is_err()
    );
    let rule = ScheduleRule {
        time: "25:00".into(),
        ..schedule()
    };
    assert!(
        library
            .set_task_schedule(other.id, other.revision, &rule, 0)
            .is_err()
    );

    let conn = rusqlite::Connection::open(&state.path).unwrap();
    conn.execute_batch(
        "WITH RECURSIVE ids(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM ids WHERE x < 1000)
        INSERT INTO task_library(template) SELECT 1 FROM ids;",
    )
    .unwrap();
    assert!(matches!(
        library.create(definition(), false),
        Err(LibraryError::Full)
    ));
}

#[test]
fn refuses_nonmatching_files_and_recovers_a_missing_snapshot() {
    let state = TestState::new();
    let library = &state.library;
    let task = state.task();
    let run = library.start_run(task.id, &key(1), 0).unwrap();
    for (port, label, bytes) in [
        ("", "file.csv", SALES),
        ("orders", "", SALES),
        ("orders", "week\n.csv", SALES),
        ("orders", "week.csv", &[][..]),
        ("orders", "week.csv", &vec![0; 1024 * 1024 + 1][..]),
        ("orders", &format!("{}.csv", "s".repeat(181)), SALES),
    ] {
        assert!(state.attach(run, port, label, bytes, false).is_err());
    }
    state
        .attach(run, "orders", "week.csv", SALES, false)
        .unwrap();
    assert!(
        state
            .attach(run, "orders", "week.csv", b"different", false)
            .is_err()
    );
    let input = oouu_core::artifact::ArtifactId::of(SALES);
    std::fs::remove_file(
        state
            ._directory
            .path()
            .join("task-inputs")
            .join(format!("{input}.blob")),
    )
    .unwrap();
    assert!(library.claim_run(&state.snapshots, 9).unwrap().is_none());
    assert_eq!(
        library.details(run, &state.results).unwrap().run.state,
        "failed"
    );
    assert!(!library.log_step(run, "Report", 10).unwrap());
    assert!(library.cancel_run(run, 11).is_err());
}

#[test]
fn records_ambiguous_watched_files_and_respects_pause_and_disconnect() {
    let state = TestState::new();
    let library = &state.library;
    let task = state.task();
    for invalid in ["", "bad:12", &"1".repeat(65)] {
        assert!(library.connect_folder(invalid).is_err());
    }
    library.connect_folder("10:20").unwrap();
    assert!(
        library
            .configure_watch(task.id, 999, "orders", "week")
            .is_err()
    );
    assert!(
        library
            .configure_watch(task.id, task.revision, "absent", "week")
            .is_err()
    );
    for invalid in [".hidden", "file\\name", "file\n", &"a".repeat(101)] {
        assert!(
            library
                .configure_watch(task.id, task.revision, "orders", invalid)
                .is_err()
        );
    }
    library
        .configure_watch(task.id, task.revision, "orders", "week")
        .unwrap();
    assert_eq!(library.watched_rules(task.id).unwrap()[0].prefix, "week");
    let dates = library
        .set_task_schedule(task.id, task.revision, &schedule(), 0)
        .unwrap();
    assert_eq!(library.resume_task_schedule(task.id, 1).unwrap(), dates[0]);
    assert!(library.admit_scheduled(dates[0]).unwrap());
    let job = library.waiting_watches().unwrap().pop().unwrap();
    assert!(
        !library
            .seen_watched_file(&job, "week.csv", "deadbeef")
            .unwrap()
    );
    library.pause_task_schedule(task.id).unwrap();
    assert!(library.waiting_watches().unwrap().is_empty());
    library.resume_task_schedule(task.id, dates[0]).unwrap();
    library
        .log_folder_wait(&job, "Several matching files are ready.", dates[0])
        .unwrap();
    library
        .log_folder_wait(&job, "Several matching files are ready.", dates[0])
        .unwrap();
    assert!(library.waiting_watches().unwrap().is_empty());
    library
        .configure_watch(task.id, task.revision, "orders", "")
        .unwrap();
    assert!(library.watched_rules(task.id).unwrap().is_empty());
    let previous = library.details(job.run, &state.results).unwrap();
    assert_eq!(
        previous
            .events
            .iter()
            .filter(|event| event.message.contains("Several"))
            .count(),
        1
    );
}

#[test]
fn deletes_finished_runs_and_keeps_the_external_occurrence_identity() {
    let state = TestState::new();
    let library = &state.library;
    let task = state.task();
    let first = library
        .set_task_schedule(task.id, task.revision, &schedule(), 0)
        .unwrap()[0];
    assert!(library.admit_scheduled(first).unwrap());
    let run = library.recent_runs(i64::MAX).unwrap().remove(0).id;
    state
        .attach(run, "orders", "week.csv", SALES, false)
        .unwrap();
    let work = library.claim_run(&state.snapshots, first).unwrap().unwrap();
    let output = work
        .admitted
        .execute(|_| unreachable!(), |_, _| true)
        .unwrap();
    let artifact = state
        .results
        .publish(&serde_json::to_vec(&output).unwrap())
        .unwrap();
    library.finish_run(run, Ok(artifact.id), first).unwrap();
    library.delete_finished_run(run).unwrap();
    library
        .collect_removed_task_blobs(&state.snapshots, &state.results)
        .unwrap();
    assert!(state.results.read(artifact.id).is_err());
    assert!(library.details(run, &state.results).is_err());
    library
        .set_task_schedule(task.id, task.revision, &schedule(), 0)
        .unwrap();
    assert!(library.admit_scheduled(first).unwrap());
    assert!(library.recent_runs(i64::MAX).unwrap().is_empty());
}

#[test]
fn protects_reused_inputs_and_refuses_replays_of_deleted_manual_runs() {
    let state = TestState::new();
    let library = &state.library;
    let task = state.task();
    let run = library.start_run(task.id, &key(1), 0).unwrap();
    state
        .attach(run, "orders", "week.csv", SALES, true)
        .unwrap();
    assert!(library.claim_run(&state.snapshots, 1).unwrap().is_some());
    library.cancel_run(run, 1).unwrap();
    library
        .finish_run(run, Err("The worker stopped."), 2)
        .unwrap();
    assert_eq!(
        library.details(run, &state.results).unwrap().run.state,
        "cancelled"
    );
    library.delete_finished_run(run).unwrap();
    assert!(matches!(
        library.start_run(task.id, &key(1), 2),
        Err(LibraryError::Missing)
    ));
    library
        .collect_removed_task_blobs(&state.snapshots, &state.results)
        .unwrap();
    assert_eq!(
        state
            .snapshots
            .read(oouu_core::artifact::ArtifactId::of(SALES))
            .unwrap(),
        SALES
    );
    let again = library.start_run(task.id, &key(2), 3).unwrap();
    assert!(
        library
            .details(again, &state.results)
            .unwrap()
            .needs
            .is_empty()
    );
    library.archive(task.id).unwrap();
    assert!(
        library
            .update(task.id, task.revision, definition())
            .is_err()
    );
    assert!(
        library
            .set_task_schedule(task.id, task.revision, &schedule(), 0)
            .is_err()
    );
    assert!(
        library
            .configure_watch(task.id, task.revision, "orders", "week")
            .is_err()
    );
}

#[test]
fn keeps_due_work_pending_when_all_task_slots_are_in_use() {
    let state = TestState::new();
    for index in 0..16 {
        let task = state.task();
        state.library.start_run(task.id, &key(index), 0).unwrap();
    }
    let next = state.task();
    let due = state
        .library
        .set_task_schedule(next.id, next.revision, &schedule(), 0)
        .unwrap()[0];
    assert!(!state.library.admit_scheduled(due).unwrap());
    assert_eq!(
        state
            .library
            .task_schedule(next.id)
            .unwrap()
            .unwrap()
            .next_at,
        Some(due)
    );
}

#[test]
fn waits_for_all_typed_inputs_and_keeps_a_paused_watch_grant_inactive() {
    let state = TestState::new();
    let library = &state.library;
    let mut source = definition();
    source.source = source
        .source
        .replace("input orders: csv", "input orders: csv\ninput totals: xlsx");
    let task = library.create(source, false).unwrap();
    let template = library.create(definition(), true).unwrap();
    library.connect_folder("10:21").unwrap();
    assert!(
        library
            .configure_watch(template.id, template.revision, "orders", "sales-")
            .is_err()
    );
    library
        .configure_watch(task.id, task.revision, "totals", "totals-")
        .unwrap();
    let due = library
        .set_task_schedule(task.id, task.revision, &schedule(), 0)
        .unwrap()[0];
    assert!(library.admit_scheduled(due).unwrap());
    let waiting = library.waiting_watches().unwrap().pop().unwrap();
    assert_eq!(waiting.suffix, ".xlsx");
    state
        .attach(waiting.run, "orders", "orders.csv", SALES, false)
        .unwrap();
    assert!(library.claim_run(&state.snapshots, due).unwrap().is_none());
    library.pause_task_schedule(task.id).unwrap();
    library
        .log_folder_wait(&waiting, "This message should never be recorded.", due)
        .unwrap();
    assert!(library.waiting_watches().unwrap().is_empty());
    assert!(
        library
            .details(waiting.run, &state.results)
            .unwrap()
            .events
            .iter()
            .all(|event| !event.message.contains("never"))
    );
    state
        .attach(
            waiting.run,
            "totals",
            "totals.xlsx",
            b"synthetic-workbook",
            false,
        )
        .unwrap();
    assert!(library.claim_run(&state.snapshots, due).unwrap().is_some());
}
