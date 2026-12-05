use hyper::body::{Body, Bytes};
use hyper::{Method, Request};
use oouu_core::journal::library::{Library, LibraryError};
use oouu_core::schedule::ScheduleRule;
use serde::Deserialize;
use serde_json::json;

use crate::Reply;
use crate::library::local;
use crate::task_runner::now;
use crate::workflows::read_json;

pub(crate) enum ScheduleRequest {
    Read(i64),
    Change(i64),
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Change {
    Preview { rule: ScheduleRule },
    Set { revision: i64, rule: ScheduleRule },
    Pause,
    Resume,
}

impl ScheduleRequest {
    pub(crate) fn parse(method: &Method, route: &str) -> Option<Self> {
        let id = route
            .strip_prefix("/api/tasks/")?
            .strip_suffix("/schedule")?
            .parse::<i64>()
            .ok()?;
        if id <= 0 {
            return None;
        }
        match *method {
            Method::GET => Some(Self::Read(id)),
            Method::POST => Some(Self::Change(id)),
            _ => None,
        }
    }

    pub(crate) async fn reply<B>(self, library: Library, request: Request<B>) -> Reply
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        match self {
            Self::Read(id) => {
                local(move || Ok(json!({ "schedule": library.task_schedule(id)? }))).await
            }
            Self::Change(id) => {
                let change: Change = match read_json(request).await {
                    Ok(value) => value,
                    Err(reply) => return *reply,
                };
                local(move || match change {
                    Change::Preview { rule } => {
                        let schedule = rule
                            .checked()
                            .map_err(|error| LibraryError::Invalid(error.into()))?;
                        Ok(json!({ "next": schedule.next_three(now()) }))
                    }
                    Change::Set { revision, rule } => Ok(
                        json!({ "next": library.set_task_schedule(id, revision, &rule, now())? }),
                    ),
                    Change::Pause => {
                        library.pause_task_schedule(id)?;
                        Ok(json!({ "paused": true }))
                    }
                    Change::Resume => {
                        Ok(json!({ "next_at": library.resume_task_schedule(id, now())? }))
                    }
                })
                .await
            }
        }
    }
}
