use http_body_util::{BodyExt, Limited};
use hyper::body::{Body, Bytes};
use hyper::header::CONTENT_TYPE;
use hyper::{Method, Request, StatusCode};
use oouu_core::oouu::{Compiled, Graph, Operation};
use oouu_core::sales_summary::MAX_SNAPSHOT_BYTES;
use oouu_core::spending::csv_headings;
use serde::Deserialize;
use serde_json::json as object;

use crate::{Reply, json};

pub(crate) const MAX_JSON_BYTES: usize = 64 * 1024;

pub(crate) const SALES: &str = include_str!("../../../examples/oouu/sales-to-email.oouu");
pub(crate) const POSITIVE: &str = include_str!("../../../examples/oouu/positive-sales.oouu");
const SPENDING: &str = include_str!("../../../examples/oouu/check-spending.oouu");
const BILLS: &str = include_str!("../../../examples/oouu/bills.oouu");
const MAINTENANCE: &str = include_str!("../../../examples/oouu/home-maintenance.oouu");
const PANTRY: &str = include_str!("../../../examples/oouu/pantry.oouu");
const RETURNS: &str = include_str!("../../../examples/oouu/returns.oouu");
const FREELANCE: &str = include_str!("../../../examples/oouu/freelancer-friday.oouu");
const FAMILY: &str = include_str!("../../../examples/oouu/family-week.oouu");

pub(crate) enum WorkflowRequest {
    Catalog,
    Validate,
    SpendingHeadings,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum WorkflowInput {
    Source { source: String },
    Graph { graph: Graph },
}

impl WorkflowRequest {
    pub(crate) fn parse(method: &Method, path: &str) -> Option<Self> {
        match (method, path) {
            (&Method::GET, "/api/workflows") => Some(Self::Catalog),
            (&Method::POST, "/api/workflows/validate") => Some(Self::Validate),
            (&Method::POST, "/api/workflows/spending-headings") => Some(Self::SpendingHeadings),
            _ => None,
        }
    }

    pub(crate) async fn reply<B>(self, request: Request<B>) -> Reply
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        match self {
            Self::Catalog => json(
                StatusCode::OK,
                object!({
                    "operations": Operation::specs(),
                    "templates": [
                        {"title": "Sales report and email draft", "source": SALES},
                        {"title": "Group positive sales", "source": POSITIVE},
                        {"title": "Check my spending", "source": SPENDING, "tags": ["Spending"], "setup": true},
                        {"title": "Check bills and renewals", "source": BILLS, "tags": ["Home"]},
                        {"title": "Plan home maintenance", "source": MAINTENANCE, "tags": ["Home"]},
                        {"title": "Plan meals from the pantry", "source": PANTRY, "tags": ["Home"]},
                        {"title": "Check returns and warranties", "source": RETURNS, "tags": ["Home"]},
                        {"title": "Freelancer Friday", "source": FREELANCE, "tags": ["Work"]},
                        {"title": "Plan the family week", "source": FAMILY, "tags": ["Family"]},
                    ],
                })
                .to_string(),
            ),
            Self::SpendingHeadings => {
                if !crate::single_header_is(request.headers(), CONTENT_TYPE, "application/octet-stream") {
                    return json(StatusCode::UNSUPPORTED_MEDIA_TYPE, r#"{"error":"Choose a CSV file."}"#);
                }
                let Ok(bytes) = Limited::new(request.into_body(), MAX_SNAPSHOT_BYTES).collect().await else {
                    return json(StatusCode::PAYLOAD_TOO_LARGE, r#"{"error":"Choose a CSV up to 1 MiB."}"#);
                };
                crate::library::local(move || {
                    csv_headings(&bytes.to_bytes())
                        .map(|headings| object!({"headings": headings}))
                        .map_err(|error| oouu_core::journal::library::LibraryError::Invalid(error.to_string()))
                }).await
            }
            Self::Validate => {
                let input: WorkflowInput = match read_json(request).await {
                    Ok(input) => input,
                    Err(reply) => return *reply,
                };
                let compiled = match input {
                    WorkflowInput::Source { source } => Compiled::parse(&source),
                    WorkflowInput::Graph { graph } => graph.compile(),
                };
                match compiled {
                    Ok(workflow) => json(
                        StatusCode::OK,
                        object!({
                            "graph": workflow.graph(),
                            "source": workflow.source(),
                        })
                        .to_string(),
                    ),
                    Err(error) => json(
                        StatusCode::UNPROCESSABLE_ENTITY,
                        object!({
                            "error": error.to_string(),
                            "line": error.line,
                        })
                        .to_string(),
                    ),
                }
            }
        }
    }
}

pub(crate) async fn read_json<B, T>(request: Request<B>) -> Result<T, Box<Reply>>
where
    B: Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    T: serde::de::DeserializeOwned,
{
    if !crate::single_header_is(request.headers(), CONTENT_TYPE, "application/json") {
        return Err(Box::new(json(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            r#"{"error":"Use a JSON request."}"#,
        )));
    }
    let bytes = Limited::new(request.into_body(), MAX_JSON_BYTES)
        .collect()
        .await
        .map_err(|_| {
            Box::new(json(
                StatusCode::PAYLOAD_TOO_LARGE,
                r#"{"error":"The request exceeded the supported size or was interrupted."}"#,
            ))
        })?
        .to_bytes();
    serde_json::from_slice(&bytes).map_err(|_| {
        Box::new(json(
            StatusCode::BAD_REQUEST,
            r#"{"error":"Check the request fields."}"#,
        ))
    })
}

#[tokio::test]
async fn statement_heading_probe_limits_the_body_before_parsing() {
    use http_body_util::Full;
    let request = Request::builder()
        .header(CONTENT_TYPE, "application/octet-stream")
        .body(Full::new(Bytes::from(vec![b'x'; MAX_SNAPSHOT_BYTES + 1])))
        .unwrap();
    let reply = WorkflowRequest::SpendingHeadings.reply(request).await;
    assert_eq!(reply.status(), StatusCode::PAYLOAD_TOO_LARGE);
}
