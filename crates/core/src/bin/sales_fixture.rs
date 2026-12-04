//! Drive the bundled deterministic workflow using a selected fixture worker.

use std::error::Error;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, absolute};
use std::time::{Duration, Instant};

#[path = "sales_fixture/workbook_summary.rs"]
mod workbook_summary;
#[path = "sales_fixture/worker.rs"]
mod worker;

use oouu_core::artifact::{ArtifactId, ArtifactStore};
use oouu_core::fixture::{
    CompiledFixture, REVIEWED_SALES_PREVIEW as REVIEWED_PREVIEW, compile_json,
};
use oouu_core::journal::backup::copy_state;
use oouu_core::journal::history::{RunHistory, RunStatus};
use oouu_core::journal::{
    CancellationRequest, RunCompletion, RunJournal, RunOutcome, RunningRun, StepOutcome,
    request_cancellation,
};
use oouu_core::tool_run::{RunState, ToolCall, ToolPlan};
use worker::{Transport, WorkerBudget};

const WORKFLOW: &[u8] =
    include_bytes!("../../../../examples/spreadsheet_report_deterministic.json");
const SALES: &[u8] = include_bytes!("../../../../examples/sales.fixture.csv");
const REQUEST_HEADER: &[u8] = b"{\"schema_version\":1,\"operation\":\"sales.preview\"}\n";
const RESPONSE_HEADER: &[u8] = b"{\"schema_version\":1,\"result\":\"sales.preview\"}\n";
const TOOLS: &[&str] = &[
    "files.select_fixture",
    "tables.summarize_fixture",
    "reports.preview_fixture",
];

enum Progress {
    AwaitSource,
    Selected(&'static [u8]),
    Summarized(Vec<u8>),
    Preview(Vec<u8>),
}

impl Progress {
    fn dispatch(
        self,
        call: &ToolCall<'_>,
        worker: &Transport,
        budget: WorkerBudget<'_>,
    ) -> Result<Self, Box<dyn Error>> {
        match (self, call.tool) {
            (Self::AwaitSource, "files.select_fixture")
                if call.inputs.len() == 1
                    && call.inputs.get("name").and_then(serde_json::Value::as_str)
                        == Some("sales.fixture.csv") =>
            {
                Ok(Self::Selected(SALES))
            }
            (Self::Selected(snapshot), "tables.summarize_fixture") if call.inputs.is_empty() => {
                let request = [REQUEST_HEADER, snapshot].concat();
                let output = worker.exchange(&request, budget)?;
                Ok(Self::Summarized(decode_worker_preview(&output)?.to_vec()))
            }
            (Self::Summarized(report), "reports.preview_fixture") if call.inputs.is_empty() => {
                Ok(Self::Preview(report))
            }
            _ => Err(format!("unexpected fixture operation at {}", call.step.as_str()).into()),
        }
    }
}

fn decode_worker_preview(bytes: &[u8]) -> Result<&[u8], Box<dyn Error>> {
    let preview = bytes
        .strip_prefix(RESPONSE_HEADER)
        .ok_or("invalid sales worker response header")?;
    validate_preview(preview)?;
    Ok(preview)
}

fn validate_preview(bytes: &[u8]) -> Result<(), Box<dyn Error>> {
    if bytes != REVIEWED_PREVIEW {
        return Err("sales preview does not match the reviewed fixture".into());
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    const USAGE: &str = "usage: sales_fixture <python-path> [artifact-directory]\n\
        or: sales_fixture isolated <slot-socket> [artifact-directory]\n\
        or: sales_fixture cancel <artifact-directory> <run-id>\n\
        or: sales_fixture copy-state <artifact-directory> <output-parent>\n\
        or: sales_fixture <summarize-csv | summarize-xlsx> <python-path | isolated slot-socket>";
    let mut arguments = std::env::args_os().skip(1);
    let python = arguments.next().ok_or(USAGE)?;
    if python == "copy-state" {
        const COPY_USAGE: &str =
            "usage: sales_fixture copy-state <artifact-directory> <output-parent>";
        let source = arguments.next().ok_or(COPY_USAGE)?;
        let output = arguments.next().ok_or(COPY_USAGE)?;
        if arguments.next().is_some() {
            return Err(COPY_USAGE.into());
        }
        let copied = copy_state(Path::new(&source), Path::new(&output))?;
        println!("{}", copied.display());
        return Ok(());
    }
    if python == "history" || python == "replay-run" {
        let directory = arguments
            .next()
            .ok_or("history and replay-run require an artifact directory")?;
        let directory = Path::new(&directory);
        let history = RunHistory::open(&directory.join("runs.sqlite3"))?;
        if python == "history" && arguments.next().is_none() {
            let rows: Vec<_> = history
                .recent()?
                .into_iter()
                .map(|row| {
                    let (status, artifact) = match row.status {
                        RunStatus::Queued => ("queued", None),
                        RunStatus::Running => ("running", None),
                        RunStatus::Cancelling => ("cancelling", None),
                        RunStatus::Cancelled => ("cancelled", None),
                        RunStatus::Failed => ("failed", None),
                        RunStatus::Interrupted => ("interrupted", None),
                        RunStatus::DemoRevisionChanged => ("demo_revision_changed", None),
                        RunStatus::Succeeded(id) => ("succeeded", Some(id.to_string())),
                    };
                    serde_json::json!({
                        "id": row.id, "workflow_id": row.workflow_id,
                        "status": status, "artifact_id": artifact,
                    })
                })
                .collect();
            println!("{}", serde_json::to_string_pretty(&rows)?);
            return Ok(());
        }
        if python == "replay-run" {
            let id: i64 = arguments
                .next()
                .and_then(|value| value.into_string().ok())
                .ok_or("replay-run requires a run ID")?
                .parse()?;
            if id < 1 || arguments.next().is_some() {
                return Err("usage: sales_fixture replay-run <artifact-directory> <run-id>".into());
            }
            let row = history.get(id)?.ok_or("run was not found")?;
            let RunStatus::Succeeded(artifact) = row.status else {
                return Err("run has no completed preview".into());
            };
            return replay_preview(directory, artifact);
        }
        return Err("usage: sales_fixture history <artifact-directory>".into());
    }
    if python == "cancel" {
        const CANCEL_USAGE: &str = "usage: sales_fixture cancel <artifact-directory> <run-id>";
        let directory = arguments.next().ok_or(CANCEL_USAGE)?;
        let id = arguments
            .next()
            .and_then(|value| value.into_string().ok())
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|id| *id > 0)
            .ok_or(CANCEL_USAGE)?;
        if arguments.next().is_some() {
            return Err(CANCEL_USAGE.into());
        }
        match request_cancellation(&Path::new(&directory).join("runs.sqlite3"), id)? {
            CancellationRequest::Accepted => println!("Cancellation requested for run {id}."),
            CancellationRequest::NotRunning => {
                return Err(format!("run {id} is not running").into());
            }
        }
        return Ok(());
    }
    if python == "recover" {
        const RECOVERY_USAGE: &str = "usage: sales_fixture recover <artifact-directory>";
        let directory = arguments.next().ok_or(RECOVERY_USAGE)?;
        if arguments.next().is_some() {
            return Err(RECOVERY_USAGE.into());
        }
        let database = Path::new(&directory).join("runs.sqlite3");
        if !database.is_file() {
            return Err("run journal was not found".into());
        }
        let count = RunJournal::open(&database)?.recover_interrupted()?;
        println!("Recovered {count} interrupted runs.");
        return Ok(());
    }
    if python == "replay" {
        let directory = arguments
            .next()
            .ok_or("usage: sales_fixture replay <artifact-directory> <sha256>")?;
        let hash = arguments
            .next()
            .and_then(|value| value.into_string().ok())
            .ok_or("replay requires a SHA-256 artifact ID")?;
        if arguments.next().is_some() {
            return Err("usage: sales_fixture replay <artifact-directory> <sha256>".into());
        }
        return replay_preview(Path::new(&directory), hash.parse::<ArtifactId>()?);
    }
    let format = match python.to_str() {
        Some("summarize-csv") => Some(workbook_summary::Format::Csv),
        Some("summarize-xlsx") => Some(workbook_summary::Format::Xlsx),
        _ => None,
    };
    if let Some(format) = format {
        let worker = select_transport(arguments.next().ok_or(USAGE)?, &mut arguments, USAGE)?;
        if arguments.next().is_some() {
            return Err(USAGE.into());
        }
        let summary = workbook_summary::summarize(format, io::stdin().lock(), &worker)?;
        io::stdout().lock().write_all(&summary)?;
        return Ok(());
    }
    let worker = if python == "confirmed" {
        let interpreter = arguments
            .next()
            .ok_or("confirmed requires a Python interpreter")?;
        let column = arguments
            .next()
            .ok_or("confirmed requires an operator-selected column")?;
        if column != "amount" {
            return Err(
                "the synthetic sales fixture only supports the confirmed amount column".into(),
            );
        }
        python_transport(interpreter, USAGE)?
    } else {
        select_transport(python, &mut arguments, USAGE)?
    };
    let artifact_directory = arguments.next();
    if arguments.next().is_some() {
        return Err(USAGE.into());
    }
    let fixture = compile_json(WORKFLOW).map_err(|error| format!("invalid fixture: {error:?}"))?;
    let report = match artifact_directory {
        Some(directory) => run_recorded(&worker, &fixture, Path::new(&directory))?,
        None => execute_fixture(&worker, &fixture, None)?,
    };
    io::stdout().lock().write_all(&report)?;
    Ok(())
}

fn select_transport(
    target: OsString,
    arguments: &mut impl Iterator<Item = OsString>,
    usage: &'static str,
) -> Result<Transport, Box<dyn Error>> {
    if target != "isolated" {
        return python_transport(target, usage);
    }
    let socket = arguments
        .next()
        .ok_or("isolated requires a worker socket")?;
    #[cfg(unix)]
    {
        Ok(Transport::UnixSlot(Path::new(".").join(socket)))
    }
    #[cfg(not(unix))]
    {
        let _ = socket;
        Err("isolated sales worker slots require Unix sockets".into())
    }
}

fn python_transport(target: OsString, usage: &'static str) -> Result<Transport, Box<dyn Error>> {
    if Path::new(&target).file_name() == Some(target.as_os_str()) {
        return Err(usage.into());
    }
    Ok(Transport::Python(absolute(target)?))
}

fn replay_preview(directory: &Path, artifact: ArtifactId) -> Result<(), Box<dyn Error>> {
    let bytes = ArtifactStore::open(directory)?.read(artifact)?;
    validate_preview(&bytes)?;
    io::stdout().lock().write_all(&bytes)?;
    Ok(())
}

fn execute_fixture(
    worker: &Transport,
    fixture: &CompiledFixture,
    mut recorded: Option<&mut RunningRun<'_>>,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let plan = ToolPlan::admit(fixture, TOOLS)
        .map_err(|error| format!("fixture admission failed: {error:?}"))?;
    let deadline = recorded.as_ref().map_or_else(
        || Instant::now() + Duration::from_secs(u64::from(fixture.plan().timeout_seconds().get())),
        |run| run.deadline(),
    );
    let mut state = plan.start();
    let mut progress = Progress::AwaitSource;
    while let RunState::Ready(ready) = state {
        let call = ready.call();
        let attempt = recorded
            .as_deref_mut()
            .map(|run| run.begin_step(call.step, call.tool))
            .transpose()?;
        let checkpoint = || {
            if let Some(attempt) = &attempt
                && attempt.cancellation_requested().map_err(io::Error::other)?
            {
                return Err(io::Error::other("sales fixture cancellation requested"));
            }
            Ok(())
        };
        let result = progress.dispatch(call, worker, WorkerBudget::new(deadline, &checkpoint));
        if let Some(attempt) = attempt {
            attempt.finish(if result.is_ok() {
                StepOutcome::Succeeded
            } else {
                StepOutcome::Failed
            })?;
        }
        progress = match result {
            Ok(next) => next,
            Err(error) => {
                let failure = ready.record_failure();
                return Err(format!("{failure:?}: {error}").into());
            }
        };
        state = ready.record_success();
    }
    let (RunState::Succeeded, Progress::Preview(report)) = (state, progress) else {
        return Err("fixture did not finish with a preview".into());
    };
    Ok(report)
}

fn run_recorded(
    worker: &Transport,
    fixture: &CompiledFixture,
    directory: &Path,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let store = ArtifactStore::open(directory)?;
    let mut journal = RunJournal::open(&directory.join("runs.sqlite3"))?;
    let mut run =
        journal.begin_with_timeout(fixture.id(), WORKFLOW, fixture.plan().timeout_seconds())?;
    let result = execute_fixture(worker, fixture, Some(&mut run)).and_then(|preview| {
        if run.cancellation_requested()? {
            return Err("sales fixture cancelled before preview publication".into());
        }
        let artifact = store.publish(&preview)?;
        Ok((preview, artifact.id))
    });
    let outcome = match &result {
        Ok((_, artifact)) => RunOutcome::Succeeded(*artifact),
        Err(_) => RunOutcome::Failed,
    };
    match run.finish(outcome)? {
        RunCompletion::Cancelled(id) => Err(format!("run {id} cancelled").into()),
        RunCompletion::Interrupted(id) => {
            Err(format!("run {id} interrupted after its worker lease expired").into())
        }
        RunCompletion::Recorded(id) => match result {
            Ok((preview, artifact)) => {
                eprintln!("Run {id} stored preview {artifact}.blob");
                Ok(preview)
            }
            Err(error) => Err(format!("run {id} failed: {error}").into()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oouu_core::workflow::StepId;
    use serde_json::Value;

    #[test]
    fn accepts_only_the_versioned_reviewed_worker_preview() {
        let valid = [RESPONSE_HEADER, REVIEWED_PREVIEW].concat();
        assert_eq!(decode_worker_preview(&valid).unwrap(), REVIEWED_PREVIEW);
        assert!(decode_worker_preview(REVIEWED_PREVIEW).is_err());
        let wrong_version = [
            b"{\"schema_version\":2,\"result\":\"sales.preview\"}\n".as_slice(),
            REVIEWED_PREVIEW,
        ]
        .concat();
        assert!(decode_worker_preview(&wrong_version).is_err());
        let forged = [
            RESPONSE_HEADER,
            br#"{"draft":{"state":"DRAFT"},"email":"not_sent"}"#,
        ]
        .concat();
        assert!(decode_worker_preview(&forged).is_err());
    }

    #[test]
    fn refuses_unexpected_selection_arguments_without_opening_a_worker() {
        let step = StepId::new("select").unwrap();
        let inputs = [("other".to_owned(), Value::from("sales.fixture.csv"))]
            .into_iter()
            .collect();
        let call = ToolCall {
            step: &step,
            tool: "files.select_fixture",
            inputs: &inputs,
        };
        assert!(
            Progress::AwaitSource
                .dispatch(
                    &call,
                    &Transport::Python("/unused".into()),
                    WorkerBudget::new(Instant::now(), &|| Ok(())),
                )
                .is_err()
        );
    }
}
