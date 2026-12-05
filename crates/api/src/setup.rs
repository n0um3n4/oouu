//! Accept a bounded setup report from the trusted preview launcher.

use std::io::{self, Read};
use std::path::PathBuf;

use hyper::body::Bytes;
use oouu_core::hardware::observe_local_hardware;
use oouu_core::model_candidate::evaluation_candidates;
use oouu_core::model_recommendation::{EvaluationStorage, recommend_cpu_evaluation};
use serde::{Deserialize, Serialize};

use crate::model_downloads::{DownloadTools, ModelDownloads, cached_model};

const MAX_REPORT_BYTES: u64 = 8 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SetupReport {
    schema_version: u8,
    storage: Check<Storage>,
    docker: Check<Docker>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model_storage: Option<Check<ModelStorage>>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum Check<T> {
    Passed { details: T },
    Blocked { action: String },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Storage {
    available_bytes: u64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Docker {
    engine_version: String,
    engine_memory_bytes: u64,
    required_container_memory_bytes: u64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ModelStorage {
    directory: PathBuf,
    available_bytes: u64,
    #[serde(skip_serializing)]
    tools: DownloadTools,
}

pub(crate) struct PreparedSetup {
    pub(crate) body: Bytes,
    pub(crate) downloads: Option<ModelDownloads>,
}

pub(crate) fn prepare(source: impl Read) -> io::Result<PreparedSetup> {
    let mut input = Vec::new();
    source.take(MAX_REPORT_BYTES + 1).read_to_end(&mut input)?;
    if input.len() as u64 > MAX_REPORT_BYTES {
        return Err(invalid("preview setup report exceeds 8 KiB"));
    }
    prepare_json(&input)
}

pub(crate) fn prepare_framed(mut source: impl Read) -> io::Result<PreparedSetup> {
    let mut header = [0; 4];
    source.read_exact(&mut header)?;
    let size = u32::from_be_bytes(header);
    if u64::from(size) > MAX_REPORT_BYTES {
        return Err(invalid("preview setup report exceeds 8 KiB"));
    }
    let mut input = vec![0; size as usize];
    source.read_exact(&mut input)?;
    prepare_json(&input)
}

fn prepare_json(input: &[u8]) -> io::Result<PreparedSetup> {
    let report: SetupReport =
        serde_json::from_slice(input).map_err(|_| invalid("invalid preview setup report"))?;
    if report.schema_version != 1 {
        return Err(invalid("unsupported preview setup report version"));
    }
    let hardware = observe_local_hardware();
    let candidates = evaluation_candidates()?;
    let storage = match &report.model_storage {
        Some(Check::Passed { details }) => Some(EvaluationStorage {
            available_bytes: details.available_bytes,
            cached_bytes: candidates
                .each_ref()
                .map(|candidate| cached_model(&details.directory, candidate).1),
        }),
        _ => None,
    };
    let response = serde_json::json!({
        "report": report,
        "hardware": hardware,
        "evaluation_candidates": candidates,
        "evaluation_recommendation": recommend_cpu_evaluation(&hardware, &candidates, storage),
    });
    let body = serde_json::to_vec(&response)?.into();
    let downloads = report.model_storage.and_then(|check| match check {
        Check::Passed { details } => Some(ModelDownloads::new(
            details.directory,
            details.tools,
            candidates,
        )),
        Check::Blocked { .. } => None,
    });
    Ok(PreparedSetup { body, downloads })
}

#[cfg(unix)]
pub(crate) async fn prepare_packaged(
    socket: Option<PathBuf>,
    directory: &std::path::Path,
) -> io::Result<Option<PreparedSetup>> {
    let Some(socket) = socket else {
        return Ok(None);
    };
    let broker = crate::model_broker::ModelBroker(socket);
    let candidates = evaluation_candidates()?;
    let space = broker.free_bytes().await;
    let model_storage = match space {
        Ok(available_bytes) => serde_json::json!({
            "status": "passed",
            "details": { "directory": directory, "available_bytes": available_bytes },
        }),
        Err(_) => serde_json::json!({
            "status": "blocked",
            "action": "Restart oouu with model downloads enabled to open model storage.",
        }),
    };
    let response = serde_json::json!({
        "report": { "schema_version": 1, "mode": "packaged", "model_storage": model_storage },
        "evaluation_candidates": candidates,
    });
    let body = serde_json::to_vec(&response)?.into();
    let downloads = space
        .ok()
        .map(|_| ModelDownloads::packaged(directory.to_owned(), broker, candidates));
    Ok(Some(PreparedSetup { body, downloads }))
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[cfg(unix)]
    #[tokio::test]
    async fn packaged_setup_reports_only_storage_and_catalog_status() {
        use std::os::unix::fs::PermissionsExt;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::UnixListener;

        let directory = tempfile::tempdir().unwrap();
        let cache = directory.path();
        std::fs::set_permissions(cache, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(prepare_packaged(None, cache).await.unwrap().is_none());
        let path = cache.join("models.sock");
        let missing = prepare_packaged(Some(path.clone()), cache)
            .await
            .unwrap()
            .unwrap();
        assert!(missing.downloads.is_none());
        let reply: Value = serde_json::from_slice(&missing.body).unwrap();
        assert_eq!(reply["report"]["model_storage"]["status"], "blocked");

        let listener = UnixListener::bind(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let worker = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 8];
            stream.read_exact(&mut request).await.unwrap();
            assert_eq!(&request, b"storage\n");
            stream
                .write_all(br#"{"available_bytes":1073741824}"#)
                .await
                .unwrap();
        });
        let setup = prepare_packaged(Some(path), cache).await.unwrap().unwrap();
        let reply: Value = serde_json::from_slice(&setup.body).unwrap();
        assert_eq!(reply["report"]["mode"], "packaged");
        assert_eq!(
            reply["report"]["model_storage"]["details"]["available_bytes"],
            1073741824
        );
        assert!(reply.get("evaluation_recommendation").is_none());
        let downloads = setup.downloads.unwrap();
        assert_eq!(
            downloads.reply(&hyper::Method::GET, "unknown").status(),
            hyper::StatusCode::NOT_FOUND
        );
        let candidate = "qwen2.5-0.5b-instruct-q4-k-m";
        assert_eq!(
            downloads.reply(&hyper::Method::GET, candidate).status(),
            hyper::StatusCode::OK
        );
        assert_eq!(
            downloads.reply(&hyper::Method::POST, candidate).status(),
            hyper::StatusCode::ACCEPTED
        );
        worker.await.unwrap();
    }

    #[test]
    fn rejects_incomplete_and_oversized_reports_on_the_launcher_pipe() {
        let oversized = (MAX_REPORT_BYTES as u32 + 1).to_be_bytes();
        for (input, expected) in [
            (&oversized[..], io::ErrorKind::InvalidData),
            (&[0, 0, 0][..], io::ErrorKind::UnexpectedEof),
            (&[0, 0, 0, 2, b'{'][..], io::ErrorKind::UnexpectedEof),
            (&[0, 0, 0, 0][..], io::ErrorKind::InvalidData),
        ] {
            assert_eq!(
                prepare_framed(input)
                    .map(|setup| setup.body)
                    .unwrap_err()
                    .kind(),
                expected
            );
        }
    }

    #[test]
    fn refuses_oversized_unversioned_and_unexpected_setup_data() {
        let mut report = json!({
            "schema_version": 1,
            "storage": {"status": "passed", "details": {"available_bytes": 1024}},
            "docker": {"status": "blocked", "action": "Start the local engine."},
        });
        let input = serde_json::to_vec(&report).unwrap();
        let enclosed: Value =
            serde_json::from_slice(&prepare(input.as_slice()).unwrap().body).unwrap();
        assert_eq!(enclosed["report"], report);

        report["schema_version"] = json!(2);
        let input = serde_json::to_vec(&report).unwrap();
        assert!(
            prepare(input.as_slice())
                .map(|setup| setup.body)
                .unwrap_err()
                .to_string()
                .contains("version")
        );

        report["schema_version"] = json!(1);
        report["docker"]["unexpected"] = json!("synthetic unknown field");
        let input = serde_json::to_vec(&report).unwrap();
        for invalid_payload in [
            input.as_slice(),
            b"{",
            b"",
            &[b' '; MAX_REPORT_BYTES as usize + 1],
        ] {
            assert_eq!(
                prepare(invalid_payload)
                    .map(|setup| setup.body)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
        }
    }
}
