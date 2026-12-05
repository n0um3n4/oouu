use hyper::body::{Body, Bytes};
use hyper::{Method, Request, StatusCode};
use oouu_core::journal::library::{Definition, Library, LibraryError};
use serde::Deserialize;
use serde_json::{Value, json as object};

use crate::{Reply, json, workflows::read_json};

pub(crate) enum LibraryRequest {
    List { after: i64 },
    Read(i64),
    Change,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Change {
    Create {
        definition: Definition,
        template: bool,
    },
    Update {
        id: i64,
        expected: i64,
        definition: Definition,
    },
    Copy {
        id: i64,
        template: bool,
    },
    Archive {
        id: i64,
    },
}

impl LibraryRequest {
    pub(crate) fn parse(method: &Method, path: &str) -> Option<Self> {
        match (method, path) {
            (&Method::GET, "/api/tasks") => Some(Self::List { after: 0 }),
            (&Method::POST, "/api/tasks") => Some(Self::Change),
            (&Method::GET, route) => {
                if let Some(after) = route.strip_prefix("/api/tasks?after=") {
                    return after
                        .parse()
                        .ok()
                        .filter(|value| *value >= 0)
                        .map(|after| Self::List { after });
                }
                route
                    .strip_prefix("/api/tasks/")?
                    .parse::<i64>()
                    .ok()
                    .filter(|id| *id > 0)
                    .map(Self::Read)
            }
            _ => None,
        }
    }

    pub(crate) async fn reply<B>(self, library: Library, request: Request<B>) -> Reply
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let change: Option<Change> = if matches!(self, Self::Change) {
            match read_json(request).await {
                Ok(value) => Some(value),
                Err(reply) => return *reply,
            }
        } else {
            None
        };
        local(move || match self {
            Self::List { after } => Ok(object!({ "tasks": library.list(false, after)?, "templates": library.list(true, after)? })),
            Self::Read(id) => Ok(object!(library.get(id)?)),
            Self::Change => match change.ok_or_else(|| LibraryError::Invalid("Choose an action.".into()))? {
                Change::Create { definition, template } => Ok(object!(library.create(definition, template)?)),
                Change::Update { id, expected, definition } => Ok(object!(library.update(id, expected, definition)?)),
                Change::Copy { id, template } => Ok(object!(library.copy(id, template)?)),
                Change::Archive { id } => {
                    library.archive(id)?;
                    Ok(object!({ "archived": true }))
                }
            },
        }).await
    }
}

pub(crate) async fn local(
    action: impl FnOnce() -> Result<Value, LibraryError> + Send + 'static,
) -> Reply {
    match tokio::task::spawn_blocking(action).await {
        Ok(Ok(value)) => json(StatusCode::OK, value.to_string()),
        Ok(Err(error)) => library_error(error),
        Err(_) => unavailable(),
    }
}

pub(crate) fn unavailable() -> Reply {
    json(
        StatusCode::SERVICE_UNAVAILABLE,
        r#"{"error":"Could not open your saved tasks. Restart oouu and try again."}"#,
    )
}

pub(crate) fn library_error(error: LibraryError) -> Reply {
    let status = match &error {
        LibraryError::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
        LibraryError::Missing => StatusCode::NOT_FOUND,
        LibraryError::Conflict => StatusCode::CONFLICT,
        LibraryError::Full => StatusCode::SERVICE_UNAVAILABLE,
        LibraryError::Journal(problem) if problem.is_storage_exhausted() => {
            StatusCode::INSUFFICIENT_STORAGE
        }
        LibraryError::Journal(_) => StatusCode::SERVICE_UNAVAILABLE,
    };
    let mut response = json(status, object!({ "error": error.to_string() }).to_string());
    if status == StatusCode::SERVICE_UNAVAILABLE {
        response
            .headers_mut()
            .insert("retry-after", hyper::header::HeaderValue::from_static("1"));
    }
    response
}

#[test]
fn full_queue_prompts_a_bounded_retry_and_rejects_invalid_pages() {
    let reply = library_error(LibraryError::Full);
    assert_eq!(reply.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(reply.headers().get("retry-after").unwrap(), "1");
    assert!(LibraryRequest::parse(&Method::GET, "/api/tasks?after=-1").is_none());
}

#[test]
fn distinguishes_full_storage_from_an_invalid_saved_record() {
    use oouu_core::journal::JournalError;
    let full =
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL), None);
    let reply = library_error(LibraryError::Journal(JournalError::from(full)));
    assert_eq!(reply.status(), StatusCode::INSUFFICIENT_STORAGE);
    let reply = library_error(LibraryError::Journal(JournalError::InvalidRecord));
    assert_eq!(reply.status(), StatusCode::SERVICE_UNAVAILABLE);
}
