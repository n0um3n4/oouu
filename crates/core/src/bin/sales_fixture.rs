//! Drive the bundled deterministic workflow using the trusted Python fixture tool.

use std::error::Error;
use std::io::{self, Write};
use std::path::{Path, absolute};
use std::process::Command;
use std::time::{Duration, Instant};

#[path = "sales_fixture/worker.rs"]
mod worker;

use oouu_core::artifact::{ArtifactId, ArtifactStore};
use oouu_core::fixture::{CompiledFixture, compile_json};
use oouu_core::journal::{RunJournal, RunOutcome};
use oouu_core::tool_run::{RunState, ToolCall, ToolPlan};

const WORKFLOW: &[u8] =
    include_bytes!("../../../../examples/spreadsheet_report_deterministic.json");
const SALES: &[u8] = include_bytes!("../../../../examples/sales.fixture.csv");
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
        python: &Path,
        deadline: Instant,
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
                invoke_python(python, snapshot, deadline).map(Self::Summarized)
            }
            (Self::Summarized(report), "reports.preview_fixture") if call.inputs.is_empty() => {
                Ok(Self::Preview(report))
            }
            _ => Err(format!("unexpected fixture operation at {}", call.step.as_str()).into()),
        }
    }
}

fn invoke_python(
    python: &Path,
    snapshot: &[u8],
    deadline: Instant,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/demo.py");
    let mut command = Command::new(python);
    command
        .args(["-I", "-B"])
        .arg(script)
        .arg("--stdin")
        .env_clear();
    let output = worker::capture(command, snapshot, deadline)?;
    validate_preview(&output)?;
    Ok(output)
}

fn validate_preview(bytes: &[u8]) -> Result<(), Box<dyn Error>> {
    let preview: serde_json::Value = serde_json::from_slice(bytes)?;
    if preview["draft"]["state"] != "DRAFT" || preview["email"] != "not_sent" {
        return Err("sales fixture tool returned an invalid draft state".into());
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    const USAGE: &str = "usage: sales_fixture <python-path> [artifact-directory]";
    let mut arguments = std::env::args_os().skip(1);
    let python = arguments.next().ok_or(USAGE)?;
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
        let bytes =
            ArtifactStore::open(Path::new(&directory))?.read(hash.parse::<ArtifactId>()?)?;
        validate_preview(&bytes)?;
        io::stdout().lock().write_all(&bytes)?;
        return Ok(());
    }
    let artifact_directory = arguments.next();
    if arguments.next().is_some() || Path::new(&python).file_name() == Some(python.as_os_str()) {
        return Err(USAGE.into());
    }
    let python = absolute(python)?;
    let fixture = compile_json(WORKFLOW).map_err(|error| format!("invalid fixture: {error:?}"))?;
    let report = match artifact_directory {
        Some(directory) => run_recorded(&python, &fixture, Path::new(&directory))?,
        None => execute_fixture(&python, &fixture)?,
    };
    io::stdout().lock().write_all(&report)?;
    Ok(())
}

fn execute_fixture(python: &Path, fixture: &CompiledFixture) -> Result<Vec<u8>, Box<dyn Error>> {
    let plan = ToolPlan::admit(fixture, TOOLS)
        .map_err(|error| format!("fixture admission failed: {error:?}"))?;
    let deadline =
        Instant::now() + Duration::from_secs(u64::from(fixture.plan().timeout_seconds().get()));
    let mut state = plan.start();
    let mut progress = Progress::AwaitSource;
    while let RunState::Ready(ready) = state {
        progress = match progress.dispatch(ready.call(), python, deadline) {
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
    python: &Path,
    fixture: &CompiledFixture,
    directory: &Path,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let store = ArtifactStore::open(directory)?;
    let mut journal = RunJournal::open(&directory.join("runs.sqlite3"))?;
    let run = journal.begin(fixture.id(), WORKFLOW)?;
    let result = execute_fixture(python, fixture).and_then(|preview| {
        let artifact = store.publish(&preview)?;
        Ok((preview, artifact.id))
    });
    match result {
        Ok((preview, artifact)) => {
            let id = run.finish(RunOutcome::Succeeded(artifact))?;
            eprintln!("Run {id} stored preview {artifact}.blob");
            Ok(preview)
        }
        Err(error) => {
            let id = run.finish(RunOutcome::Failed)?;
            Err(format!("run {id} failed: {error}").into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oouu_core::workflow::StepId;
    use serde_json::Value;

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
                .dispatch(&call, Path::new("/unused"), Instant::now())
                .is_err()
        );
    }
}
