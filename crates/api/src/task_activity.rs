use http_body_util::{BodyExt, Limited};
use hyper::body::{Body, Bytes};
use hyper::{Method, Request, StatusCode};
use oouu_core::journal::library::LibraryError;
use oouu_core::journal::queue::RequestKey;
use oouu_core::journal::task_runs::FileSelection;
use oouu_core::sales_summary::MAX_SNAPSHOT_BYTES;
use serde_json::json as object;

use crate::library::local;
use crate::task_runner::{TaskState, now};
use crate::{Reply, json};

pub(crate) enum ActivityRequest {
    List(i64),
    Today,
    Details(i64),
    Run(i64),
    Cancel(i64),
    Copy(i64),
    Delete(i64),
    Review(i64),
    ReviewDate(i64),
    File(i64, String),
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CopyRequest {
    template: bool,
}

impl ActivityRequest {
    pub(crate) fn parse(method: &Method, path: &str) -> Option<Self> {
        if method == Method::GET {
            if path == "/api/today" {
                return Some(Self::Today);
            }
            if path == "/api/activity" {
                return Some(Self::List(i64::MAX));
            }
            if let Some(before) = path.strip_prefix("/api/activity?before=") {
                return positive(before).map(Self::List);
            }
            return positive(path.strip_prefix("/api/activity/")?).map(Self::Details);
        }
        if method != Method::POST {
            return None;
        }
        if let Some(date) = path
            .strip_prefix("/api/dates/")
            .and_then(|path| path.strip_suffix("/done"))
        {
            return positive(date).map(Self::ReviewDate);
        }
        if let Some(id) = path
            .strip_prefix("/api/tasks/")
            .and_then(|path| path.strip_suffix("/run"))
        {
            return positive(id).map(Self::Run);
        }
        let (id, action) = path.strip_prefix("/api/activity/")?.split_once('/')?;
        let id = positive(id)?;
        if action == "delete" {
            return Some(Self::Delete(id));
        }
        if action == "copy" {
            return Some(Self::Copy(id));
        }
        if action == "cancel" {
            return Some(Self::Cancel(id));
        }
        if action == "review" {
            return Some(Self::Review(id));
        }
        let port = action.strip_prefix("files/")?;
        oouu_core::workflow::StepId::new(port).ok()?;
        Some(Self::File(id, port.to_owned()))
    }

    pub(crate) async fn reply<B>(self, state: TaskState, request: Request<B>) -> Reply
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        match self {
            Self::Today => local(move || Ok(object!(state.library.today()?))).await,
            Self::List(before) => {
                local(move || Ok(object!({"runs": state.library.recent_runs(before)?}))).await
            }
            Self::Details(id) => {
                local(move || Ok(object!(state.library.details(id, &state.results)?))).await
            }
            Self::Delete(id) => {
                local(move || {
                    state.library.delete_finished_run(id)?;
                    Ok(object!({"removed":true}))
                })
                .await
            }
            Self::Review(id) => {
                local(move || {
                    state.library.mark_reviewed(id, now())?;
                    Ok(object!({"reviewed": true}))
                })
                .await
            }
            Self::ReviewDate(id) => {
                local(move || {
                    state.library.mark_date_done(id, now())?;
                    Ok(object!({"done":true}))
                })
                .await
            }
            Self::Copy(id) => {
                let request: CopyRequest = match crate::workflows::read_json(request).await {
                    Ok(value) => value,
                    Err(reply) => return *reply,
                };
                local(move || Ok(object!(state.library.copy_task_run(id, request.template)?))).await
            }
            Self::Cancel(id) => {
                local(move || {
                    state.library.cancel_run(id, now())?;
                    Ok(object!({"cancelled": true}))
                })
                .await
            }
            Self::Run(task) => {
                let key = request
                    .headers()
                    .get("idempotency-key")
                    .and_then(|value| value.to_str().ok())
                    .and_then(RequestKey::parse);
                local(move || {
                    let key = key.ok_or_else(|| {
                        LibraryError::Invalid("Could not identify the run request.".into())
                    })?;
                    Ok(object!({"id": state.library.start_run(task, &key, now())?}))
                })
                .await
            }
            Self::File(run, port) => {
                let Some(value) = request
                    .headers()
                    .get("x-oouu-filename")
                    .and_then(|value| value.to_str().ok())
                else {
                    return json(
                        StatusCode::BAD_REQUEST,
                        r#"{"error":"Choose a file first."}"#,
                    );
                };
                let Some(label) = decode_name(value) else {
                    return json(
                        StatusCode::BAD_REQUEST,
                        r#"{"error":"The filename could not be read."}"#,
                    );
                };
                let remember = request
                    .headers()
                    .get("x-oouu-remember")
                    .is_some_and(|value| value == "true");
                let Ok(bytes) = Limited::new(request.into_body(), MAX_SNAPSHOT_BYTES)
                    .collect()
                    .await
                else {
                    return json(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        r#"{"error":"Choose a spreadsheet up to 1 MiB."}"#,
                    );
                };
                local(move || {
                    state.library.attach_file(
                        FileSelection {
                            run,
                            port: &port,
                            label: &label,
                            bytes: &bytes.to_bytes(),
                            remember,
                        },
                        &state.snapshots,
                        now(),
                    )?;
                    Ok(object!({"attached": true}))
                })
                .await
            }
        }
    }
}

fn positive(value: &str) -> Option<i64> {
    value.parse().ok().filter(|id| *id > 0)
}

fn decode_name(value: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(value.len().min(180));
    let mut input = value.as_bytes().iter().copied();
    while let Some(next) = input.next() {
        let byte = if next == b'%' {
            let first = char::from(input.next()?).to_digit(16)?;
            let second = char::from(input.next()?).to_digit(16)?;
            u8::try_from(first * 16 + second).ok()?
        } else {
            next
        };
        bytes.push(byte);
        if bytes.len() > 180 {
            return None;
        }
    }
    String::from_utf8(bytes).ok()
}

#[test]
fn validates_encoded_names_before_capturing_a_snapshot() {
    assert_eq!(
        decode_name("test%20%C3%A9.csv").as_deref(),
        Some("test é.csv")
    );
    for name in ["bad%h3", "bad%e", "%FF", &"x".repeat(181)] {
        assert!(decode_name(name).is_none(), "{name}");
    }
}

#[tokio::test]
async fn rejects_missing_or_invalid_file_labels_and_oversized_uploads() {
    use http_body_util::Full;
    assert!(ActivityRequest::parse(&Method::OPTIONS, "/api/activity/1").is_none());
    let root = tempfile::tempdir().unwrap();
    let state = TaskState::open(root.path()).unwrap();
    for (filename, size, expected) in [
        (None, 0, StatusCode::BAD_REQUEST),
        (Some("malformed%q0.csv"), 0, StatusCode::BAD_REQUEST),
        (
            Some("large.csv"),
            MAX_SNAPSHOT_BYTES + 1,
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
    ] {
        let mut request = Request::builder();
        if let Some(filename) = filename {
            request = request.header("x-oouu-filename", filename);
        }
        let reply = ActivityRequest::File(1, "orders".into())
            .reply(
                state.clone(),
                request.body(Full::new(Bytes::from(vec![0; size]))).unwrap(),
            )
            .await;
        assert_eq!(reply.status(), expected);
    }
}
