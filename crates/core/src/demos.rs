//! Deterministic role handoffs over small, bundled synthetic inputs.

mod family;
mod job;
pub(crate) mod meals;
mod money;
mod quotes;
#[cfg(test)]
mod regression;
pub(crate) mod returns;
mod schedule;
mod spending;
mod volunteers;

use std::io;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::artifact::ArtifactId;
use crate::fixture::{CompiledFixture, MAX_FIXTURE_BYTES, compile_json};
use crate::journal::{RunningRun, StepOutcome};
use crate::tool_run::{RunState, ToolPlan};

const PLAN: &[u8] = include_bytes!("../../../examples/demos/workflow.json");
const TOOLS: [&str; 3] = ["demo.read", "demo.verify", "demo.present"];
type Executor = fn(&[Source<'_>], Option<&mut RunningRun<'_>>) -> io::Result<Value>;

#[derive(Clone, Copy)]
pub struct Demo {
    pub id: &'static str,
    pub title: &'static str,
    inputs: &'static [Source<'static>],
    execute: Executor,
}

struct Source<'input> {
    name: &'input str,
    text: &'input str,
}

pub const CATALOG: &[Demo] = &[
    Demo {
        id: "repair-quotes",
        title: "Compare repair quotes",
        inputs: &[Source {
            name: "repair-quotes.txt",
            text: include_str!("../../../examples/demos/repair-quotes.txt"),
        }],
        execute: run::<quotes::Quotes>,
    },
    Demo {
        id: "monthly-spending",
        title: "Review monthly spending",
        inputs: &[
            Source {
                name: "spending-export-a.csv",
                text: include_str!("../../../examples/demos/spending-export-a.csv"),
            },
            Source {
                name: "spending-export-b.csv",
                text: include_str!("../../../examples/demos/spending-export-b.csv"),
            },
        ],
        execute: run::<spending::Spending>,
    },
    Demo {
        id: "family-week",
        title: "Plan the family week",
        inputs: &[
            Source {
                name: "school-notices.csv",
                text: include_str!("../../../examples/demos/school-notices.csv"),
            },
            Source {
                name: "sports-schedule.csv",
                text: include_str!("../../../examples/demos/sports-schedule.csv"),
            },
            Source {
                name: "appointments.csv",
                text: include_str!("../../../examples/demos/appointments.csv"),
            },
        ],
        execute: run::<family::FamilyWeek>,
    },
    Demo {
        id: "returns-and-warranties",
        title: "Track returns and warranties",
        inputs: &[
            Source {
                name: "purchase-receipts.csv",
                text: include_str!("../../../examples/demos/purchase-receipts.csv"),
            },
            Source {
                name: "return-policies.json",
                text: include_str!("../../../examples/demos/return-policies.json"),
            },
        ],
        execute: run::<returns::Returns>,
    },
    Demo {
        id: "job-application",
        title: "Prepare a job application",
        inputs: &[
            Source {
                name: "sample-experience.json",
                text: include_str!("../../../examples/demos/sample-experience.json"),
            },
            Source {
                name: "sample-role.json",
                text: include_str!("../../../examples/demos/sample-role.json"),
            },
        ],
        execute: run::<job::Application>,
    },
    Demo {
        id: "pantry-meal-plan",
        title: "Plan meals from the pantry",
        inputs: &[
            Source {
                name: "pantry-stock.json",
                text: include_str!("../../../examples/demos/pantry-stock.json"),
            },
            Source {
                name: "meal-choices.json",
                text: include_str!("../../../examples/demos/meal-choices.json"),
            },
        ],
        execute: run::<meals::MealPlan>,
    },
    Demo {
        id: "volunteer-roster",
        title: "Organize a volunteer event",
        inputs: &[
            Source {
                name: "volunteer-shifts.csv",
                text: include_str!("../../../examples/demos/volunteer-shifts.csv"),
            },
            Source {
                name: "volunteer-signups.csv",
                text: include_str!("../../../examples/demos/volunteer-signups.csv"),
            },
        ],
        execute: run::<volunteers::Volunteers>,
    },
];

#[derive(Debug, Serialize)]
pub struct SourceDigest {
    pub name: &'static str,
    pub sha256: String,
}

#[derive(Debug, Serialize)]
pub struct DemoReport {
    pub schema_version: u8,
    pub template: &'static str,
    pub title: &'static str,
    pub sources: Vec<SourceDigest>,
    pub workflow_sha256: String,
    pub stages: [&'static str; 3],
    pub result: Value,
}

impl Demo {
    pub fn find(id: &str) -> Option<Self> {
        CATALOG.iter().copied().find(|demo| demo.id == id)
    }

    pub(crate) fn fingerprint(self) -> [u8; 32] {
        let mut hash = Sha256::new();
        // Bump the revision when bundled execution semantics change.
        hash.update(b"oouu-bundled-demo-v1\0");
        hash.update(self.id.as_bytes());
        hash.update(b"\0");
        hash.update(Sha256::digest(PLAN));
        for source in self.inputs {
            hash.update(source.name.as_bytes());
            hash.update(b"\0");
            hash.update(Sha256::digest(source.text));
        }
        hash.finalize().into()
    }

    pub fn run(self) -> io::Result<DemoReport> {
        self.report(None)
    }

    pub(crate) fn report(self, run: Option<&mut RunningRun<'_>>) -> io::Result<DemoReport> {
        Ok(DemoReport {
            schema_version: 1,
            template: self.id,
            title: self.title,
            sources: self
                .inputs
                .iter()
                .map(|input| SourceDigest {
                    name: input.name,
                    sha256: ArtifactId::of(input.text.as_bytes()).to_string(),
                })
                .collect(),
            workflow_sha256: ArtifactId::of(PLAN).to_string(),
            stages: TOOLS,
            result: (self.execute)(self.inputs, run)?,
        })
    }
}

trait Task {
    type Read<'input>;
    type Verified<'input>;

    fn read<'a>(inputs: &[Source<'a>]) -> io::Result<Self::Read<'a>>;
    fn verify(input: Self::Read<'_>) -> io::Result<Self::Verified<'_>>;
    fn present(input: Self::Verified<'_>) -> Value;
}

pub(crate) fn compile_demo_plan() -> io::Result<CompiledFixture> {
    compile_json(PLAN).map_err(|error| io::Error::other(format!("{error:?}")))
}

fn run<T: Task>(inputs: &[Source<'_>], mut run: Option<&mut RunningRun<'_>>) -> io::Result<Value> {
    if inputs
        .iter()
        .any(|input| input.text.len() > MAX_FIXTURE_BYTES)
    {
        return Err(invalid("demo input exceeds 64 KiB"));
    }
    let compiled = compile_demo_plan()?;
    let plan = ToolPlan::admit(&compiled, &TOOLS)
        .map_err(|error| io::Error::other(format!("{error:?}")))?;
    let deadline = run.as_ref().map_or_else(
        || Instant::now() + Duration::from_secs(u64::from(compiled.plan().timeout_seconds().get())),
        |recorded| recorded.deadline(),
    );
    let (state, parsed) = stage(plan.start(), TOOLS[0], deadline, &mut run, || {
        T::read(inputs)
    })?;
    let (state, checked) = stage(state, TOOLS[1], deadline, &mut run, || T::verify(parsed))?;
    let (state, report) = stage(state, TOOLS[2], deadline, &mut run, || {
        Ok(T::present(checked))
    })?;
    match state {
        RunState::Succeeded => Ok(report),
        _ => Err(invalid("demo plan has extra stages")),
    }
}

fn stage<'plan, T>(
    state: RunState<'plan>,
    tool: &str,
    deadline: Instant,
    run: &mut Option<&mut RunningRun<'_>>,
    action: impl FnOnce() -> io::Result<T>,
) -> io::Result<(RunState<'plan>, T)> {
    let RunState::Ready(ready) = state else {
        return Err(invalid("demo stage is missing"));
    };
    let call = ready.call();
    if call.tool != tool || !call.inputs.is_empty() {
        return Err(invalid("demo stage differs from its approved contract"));
    }
    if Instant::now() >= deadline {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "demo deadline reached",
        ));
    }
    let attempt = run
        .as_deref_mut()
        .map(|run| run.begin_step(call.step, call.tool))
        .transpose()
        .map_err(io::Error::other)?;
    let result = action().and_then(|value| {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "demo deadline reached",
            ));
        }
        Ok(value)
    });
    if let Some(attempt) = attempt {
        let outcome = if result.is_ok() {
            StepOutcome::Succeeded
        } else {
            StepOutcome::Failed
        };
        attempt.finish(outcome).map_err(io::Error::other)?;
    }
    match result {
        Ok(value) => Ok((ready.record_success(), value)),
        Err(error) => {
            let _failed = ready.record_failure();
            Err(error)
        }
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repair_comparison_preserves_evidence_and_flags_mismatches() {
        let demo = Demo::find("repair-quotes").unwrap();
        let report = demo.run().unwrap();
        assert_eq!(report.stages, TOOLS);
        assert_eq!(report.result["quotes"][0]["total_minor"], "696000");
        assert_eq!(report.result["quotes"][1]["disposal"], Value::Null);
        assert_eq!(
            report.result["quotes"][1]["source_lines"],
            serde_json::json!([9, 14])
        );
        assert_eq!(report.result["questions"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn shared_runner_rejects_invalid_input_and_expired_work() {
        let input = |text| {
            [Source {
                name: "fixture",
                text,
            }]
        };
        let oversized = "x".repeat(MAX_FIXTURE_BYTES + 1);
        assert!(run::<quotes::Quotes>(&input(&oversized), None).is_err());
        assert!(run::<quotes::Quotes>(&input("missing quote fields"), None).is_err());
        let compiled = compile_json(PLAN).unwrap();
        let start = || ToolPlan::admit(&compiled, &TOOLS).unwrap().start();
        let future = Instant::now() + Duration::from_secs(5);
        assert!(stage(start(), TOOLS[1], future, &mut None, || Ok(())).is_err());
        let overdue = stage(start(), TOOLS[0], Instant::now(), &mut None, || Ok(())).unwrap_err();
        assert_eq!(overdue.kind(), io::ErrorKind::TimedOut);
        assert!(stage(RunState::Succeeded, TOOLS[0], future, &mut None, || Ok(())).is_err());
    }

    #[test]
    fn stage_refuses_unapproved_arguments_and_journals_execution_failure() {
        let altered = std::str::from_utf8(PLAN).unwrap().replace(
            r#""tool": "demo.read""#,
            r#""tool": "demo.read", "inputs": {"format": "unknown"}"#,
        );
        let altered = compile_json(altered.as_bytes()).unwrap();
        let plan = ToolPlan::admit(&altered, &TOOLS).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let result = stage(
            plan.start(),
            TOOLS[0],
            deadline,
            &mut None,
            || -> io::Result<()> { panic!("an unapproved call must not run") },
        );
        assert!(result.is_err());

        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("runs.sqlite3");
        let mut journal = crate::journal::RunJournal::open(&path).unwrap();
        let mut run = journal.begin("repair-quotes", PLAN).unwrap();
        let approved = compile_json(PLAN).unwrap();
        let approved = ToolPlan::admit(&approved, &TOOLS).unwrap();
        let failure = stage(
            approved.start(),
            TOOLS[0],
            deadline,
            &mut Some(&mut run),
            || Err::<(), _>(invalid("synthetic read error")),
        );
        assert!(failure.is_err());
        run.finish(crate::journal::RunOutcome::Failed).unwrap();
        let saved: String = rusqlite::Connection::open(path)
            .unwrap()
            .query_row("SELECT state FROM step_attempts", [], |row| row.get(0))
            .unwrap();
        assert_eq!(saved, "failed");
    }
}
