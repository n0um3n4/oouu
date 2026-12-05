#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use oouu_core::artifact::ArtifactStore;
use oouu_core::demos::Demo;
use oouu_core::fixture::REVIEWED_SALES_PREVIEW;
use oouu_core::journal::imports::{ImportCompletion, ImportIdentity, ImportStatus};
use oouu_core::journal::queue::{RequestKey, enqueue};
use oouu_core::journal::{RunCompletion, RunJournal, RunOutcome, request_cancellation};
use oouu_core::sales_summary::SalesFormat;
use rusqlite::Connection;
use serde_json::Value;

struct Preview {
    child: Child,
    address: SocketAddr,
    origin: String,
    code: String,
}

impl Drop for Preview {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Preview {
    fn launch(directory: Option<&Path>, ui: Option<&Path>) -> Self {
        Self::start(directory, ui, false)
    }

    fn start(directory: Option<&Path>, ui: Option<&Path>, demos: bool) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_oouu-api"));
        command.arg("0").args(directory).args(ui);
        if demos {
            command.arg("--run-demos");
        }
        Self::spawn(command)
    }

    fn spawn(command: Command) -> Self {
        Self::spawn_with_input(command, None)
    }

    fn spawn_with_input(mut command: Command, input: Option<&[u8]>) -> Self {
        if input.is_some() {
            command.stdin(Stdio::piped());
        }
        let mut child = command.stdout(Stdio::piped()).spawn().unwrap();
        if let Some(input) = input {
            child.stdin.take().unwrap().write_all(input).unwrap();
        }
        Self::from_child(child)
    }

    fn from_child(mut child: Child) -> Self {
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let origin = lines.next().unwrap().unwrap();
        let address: SocketAddr = origin.strip_prefix("http://").unwrap().parse().unwrap();
        let code = lines.next().unwrap().unwrap();
        let code = code.strip_prefix("Pairing code ").unwrap().to_owned();
        assert_eq!(address.ip(), Ipv4Addr::LOCALHOST);
        Self {
            child,
            address,
            origin,
            code,
        }
    }

    fn request(&self, method: &str, path: &str, headers: &str) -> String {
        self.request_body(method, path, headers, b"")
    }

    fn request_body(&self, method: &str, path: &str, headers: &str, data: &[u8]) -> String {
        let mut stream = TcpStream::connect_timeout(&self.address, Duration::from_secs(2)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: {}\r\n{headers}\r\n",
            self.address
        )
        .unwrap();
        stream.write_all(data).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    fn stop(mut self) {
        assert!(
            Command::new("kill")
                .args(["-INT", &self.child.id().to_string()])
                .status()
                .unwrap()
                .success()
        );
        assert!(self.child.wait().unwrap().success());
    }

    fn pair(&self) -> String {
        let headers = format!(
            "Origin: {}\r\nAuthorization: Bearer {}\r\n",
            self.origin, self.code
        );
        let response = self.request("POST", "/api/session", &headers);
        assert!(response.starts_with("HTTP/1.1 200 "));
        let token: Value = serde_json::from_str(body(&response)).unwrap();
        format!(
            "Authorization: Bearer {}\r\n",
            token["token"].as_str().unwrap()
        )
    }
}

#[test]
fn setup_report_requires_pairing_and_the_listener_origin() {
    let root = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_oouu-api"));
    command.arg("0").arg(root.path()).arg("--setup-report");
    let report = serde_json::json!({
        "schema_version": 1,
        "storage": {"status": "blocked", "action": "Choose a writable local directory."},
        "model_storage": {"status": "blocked", "action": "Choose a private model folder."},
        "docker": {"status": "passed", "details": {
            "engine_version": "28.5.2",
            "engine_memory_bytes": 536_870_912,
            "required_container_memory_bytes": 134_217_728,
        }},
    });
    let preview = Preview::spawn_with_input(command, Some(report.to_string().as_bytes()));
    let route = "/api/setup";
    assert!(
        preview
            .request("GET", route, "")
            .starts_with("HTTP/1.1 401 ")
    );
    let download_route = "/api/model-downloads/unknown";
    let unpaired = preview.request("GET", download_route, "");
    assert!(unpaired.starts_with("HTTP/1.1 401 "));
    let auth = preview.pair();
    let paired = preview.request("GET", download_route, &auth);
    assert!(paired.starts_with("HTTP/1.1 404 "));
    let wrong_origin = format!("{auth}Origin: https://example.invalid\r\n");
    assert!(
        preview
            .request("GET", route, &wrong_origin)
            .starts_with("HTTP/1.1 403 ")
    );
    let response = preview.request("GET", route, &auth);
    assert!(response.starts_with("HTTP/1.1 200 "));
    assert!(response.contains("cache-control: no-store"));
    let response: Value = serde_json::from_str(body(&response)).unwrap();
    assert_eq!(response["report"], report);
    let hardware = &response["hardware"];
    assert_eq!(hardware["os"], std::env::consts::OS);
    assert_eq!(hardware["architecture"], std::env::consts::ARCH);
    let memory = &hardware["memory"];
    assert!(memory["proc_available_bytes"].is_null() || memory["proc_available_bytes"].is_u64());
    match memory["visible_cgroup"]["status"].as_str().unwrap() {
        "limited" => assert!(memory["visible_cgroup"]["headroom_bytes"].is_u64()),
        "unknown" | "no_visible_limit" => {}
        status => panic!("unexpected cgroup observation {status}"),
    }
    let candidates = response["evaluation_candidates"].as_array().unwrap();
    assert_eq!(candidates.len(), 2);
    for (entry, size) in candidates.iter().zip([491_400_032, 1_117_320_736]) {
        assert_eq!(entry["qualification"], "candidate");
        assert_eq!(entry["license_id"], "Apache-2.0");
        assert_eq!(entry["size_bytes"], size);
    }
    assert!(
        preview
            .request(
                "POST",
                route,
                &format!("{auth}Origin: {}\r\n", preview.origin)
            )
            .starts_with("HTTP/1.1 404 ")
    );
    preview.stop();

    let plain = Preview::launch(None, None);
    assert_eq!(
        body(&plain.request("GET", route, &plain.pair())),
        r#"{"report":null}"#
    );
    plain.stop();
}

#[test]
fn authorizes_only_bodyless_model_downloads_for_catalog_entries() {
    let root = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_oouu-api"));
    command.arg("0").arg(root.path()).arg("--setup-report");
    // The missing executable exercises failure reporting without opening a network connection.
    let report = serde_json::json!({
        "schema_version": 1,
        "storage": {"status": "blocked", "action": "Synthetic fixture"},
        "docker": {"status": "blocked", "action": "Synthetic fixture"},
        "model_storage": {"status": "passed", "details": {
            "directory": root.path(), "available_bytes": 1_000_000_000,
            "tools": {
                "source": root.path(), "python": "/fixture/python", "setpriv": root.path().join("missing-setpriv"),
                "cache_identity": "1:1",
            },
        }},
    });
    let preview = Preview::spawn_with_input(command, Some(report.to_string().as_bytes()));
    let auth = preview.pair();
    let response = preview.request("GET", "/api/setup", &auth);
    let setup: Value = serde_json::from_str(body(&response)).unwrap();
    let storage = &setup["report"]["model_storage"]["details"];
    assert!(storage.get("tools").is_none());
    assert_eq!(
        storage["directory"].as_str().unwrap(),
        root.path().to_str().unwrap()
    );
    let id = setup["evaluation_candidates"][0]["id"].as_str().unwrap();
    let download = format!("/api/model-downloads/{id}");
    let pause = format!("{download}/pause");
    let origin = format!("Origin: {}\r\n", preview.origin);
    let paired = format!("{auth}{origin}");
    let body_headers = format!("{paired}Content-Length: 2\r\n");
    let unexpected_body = preview.request_body("POST", &download, &body_headers, b"{}");
    assert!(unexpected_body.starts_with("HTTP/1.1 400 "));
    for (method, path, headers, status) in [
        ("GET", download.as_str(), "", "401"),
        ("POST", download.as_str(), origin.as_str(), "401"),
        ("POST", download.as_str(), auth.as_str(), "403"),
        (
            "POST",
            "/api/model-downloads/unpinned",
            paired.as_str(),
            "404",
        ),
        ("GET", download.as_str(), auth.as_str(), "200"),
        ("POST", pause.as_str(), paired.as_str(), "409"),
        ("POST", download.as_str(), paired.as_str(), "503"),
    ] {
        let response = preview.request(method, path, headers);
        assert!(
            response.starts_with(&format!("HTTP/1.1 {status} ")),
            "{response}"
        );
    }
    preview.stop();
}

#[tokio::test]
async fn imports_only_the_paired_snapshot_with_bounded_admission() {
    use oouu_core::artifact::ArtifactId;
    use std::os::unix::fs::PermissionsExt;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let directory = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let socket = directory.path().join("import.sock");
    let broker = tokio::net::UnixListener::bind(&socket).unwrap();
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600)).unwrap();
    let mut api = Command::new(env!("CARGO_BIN_EXE_oouu-api"));
    api.arg("0")
        .arg(directory.path())
        .arg("--import-socket")
        .arg(socket);
    let preview = Preview::spawn(api);
    let auth = preview.pair();
    let origin = format!("Origin: {}\r\n", preview.origin);
    let key = "0123456789abcdef0123456789abcdef";
    let data = b"order_id,currency,amount\none,MXN,0.09\n";
    let route = "/api/sales-import";
    let upload = "/api/sales-import/csv";
    let headers = format!("Content-Type: application/octet-stream\r\nIdempotency-Key: {key}\r\n");
    let send = |prefix: &str, details: &str, source: &[u8]| {
        preview.request_body("POST", upload, &format!("{prefix}{details}"), source)
    };
    assert!(
        preview
            .request("GET", route, "")
            .starts_with("HTTP/1.1 401 ")
    );
    assert_eq!(
        body(&preview.request("GET", route, &auth)),
        r#"{"enabled":true}"#
    );
    assert!(send(&auth, &headers, b"").starts_with("HTTP/1.1 403 "));
    assert!(send(&origin, &headers, b"").starts_with("HTTP/1.1 401 "));
    let authorized = format!("{auth}{origin}");
    for (input, expected) in [
        ("".into(), 400),
        (format!("Idempotency-Key: {key}\r\n"), 415),
        (headers.clone(), 400),
        (format!("{headers}Content-Length: 1048577\r\n"), 413),
    ] {
        assert!(send(&authorized, &input, b"").starts_with(&format!("HTTP/1.1 {expected} ")));
    }

    let details = format!("{headers}Content-Length: {}\r\n", data.len());
    let accepted = send(&authorized, &details, data);
    assert!(accepted.starts_with("HTTP/1.1 202 "));
    let (mut peer, _) = tokio::time::timeout(Duration::from_secs(3), broker.accept())
        .await
        .unwrap()
        .unwrap();
    let mut frame = Vec::new();
    tokio::time::timeout(Duration::from_secs(3), peer.read_to_end(&mut frame))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(frame, [b"sales.csv.v1\n".as_slice(), data].concat());
    let receipt = format!("{route}/{key}");
    assert_eq!(
        body(&preview.request("GET", &receipt, &auth)),
        r#"{"status":"running"}"#
    );
    assert!(send(&authorized, &details, data).starts_with("HTTP/1.1 409 "));
    let summary = serde_json::json!({"source_sha256": ArtifactId::of(data).to_string(),
        "source_lines": [2], "csv_contract": "synthetic-sales-csv-v1",
        "rows": 1, "currency": "MXN", "total": "0.09"});
    peer.write_all(format!("ok\n{summary}").as_bytes())
        .await
        .unwrap();
    drop(peer);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let response = preview.request("GET", &receipt, &auth);
        let state: Value = serde_json::from_str(body(&response)).unwrap();
        if state["status"] == "complete" {
            assert_eq!(state["summary"], summary);
            assert_eq!(
                state["report"],
                format!(
                    "Sales summary\n\nTotal: MXN 0.09\nRows: 1\nSource SHA-256: {}\n\
                     CSV lines: 2\nContract: synthetic-sales-csv-v1\nOrder ID column: order_id\n\
                     Currency column: currency\nSale amount column: amount\n",
                    ArtifactId::of(data),
                )
            );
            break;
        }
        assert_eq!(state["status"], "running");
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(body(&send(&authorized, &details, data)), body(&accepted));
    assert!(send(&authorized, &details, &vec![b'x'; data.len()]).starts_with("HTTP/1.1 409 "));
    preview.stop();
}

#[test]
fn paired_requests_dispatch_bundled_work_with_idempotent_retry() {
    let directory = tempfile::tempdir().unwrap();
    let preview = Preview::start(Some(directory.path()), None, true);
    let route = "/api/demos/repair-quotes/run";
    let auth = preview.pair();
    let origin = format!("Origin: {}\r\n", preview.origin);
    let key = format!("Idempotency-Key: {}\r\n", "a".repeat(32));
    let status = |path: &str, headers: &str, expected: u16| {
        let response = preview.request("POST", path, headers);
        assert!(response.starts_with(&format!("HTTP/1.1 {expected} ")));
        response
    };
    assert!(
        preview
            .request("GET", "/api/demos", "")
            .starts_with("HTTP/1.1 401 ")
    );
    let catalogue: Value =
        serde_json::from_str(body(&preview.request("GET", "/api/demos", &auth))).unwrap();
    assert_eq!(catalogue["demos"].as_array().unwrap().len(), 7);
    status(route, &format!("{origin}{key}"), 401);
    status(route, &format!("{auth}{key}"), 403);
    status(route, &format!("{origin}{auth}"), 400);
    status(route, &format!("{origin}{auth}{key}{key}"), 400);
    let authorized = format!("{origin}{auth}{key}");
    let first = status(route, &authorized, 202);
    let retry = status(route, &authorized, 202);
    assert_eq!(body(&first), body(&retry));
    assert_eq!(
        serde_json::from_str::<Value>(body(&first)).unwrap()["id"],
        "1"
    );
    status("/api/demos/monthly-spending/run", &authorized, 409);
    status("/api/demos/unknown/run", &authorized, 404);
    let deadline = Instant::now() + Duration::from_secs(3);
    let report = loop {
        let response = preview.request("GET", "/api/runs/1/result", &auth);
        if response.starts_with("HTTP/1.1 200 ") {
            break serde_json::from_str::<Value>(body(&response)).unwrap();
        }
        assert!(response.starts_with("HTTP/1.1 409 ") && Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(report["template"], "repair-quotes");
    let runs: Value =
        serde_json::from_str(body(&preview.request("GET", "/api/runs", &auth))).unwrap();
    assert_eq!(runs["runs"].as_array().unwrap().len(), 1);
    preview.stop();
}

#[test]
fn interrupted_demo_retry_requires_pairing_and_runs_the_linked_follow_up_once() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("runs.sqlite3");
    let store = ArtifactStore::open(directory.path()).unwrap();
    let mut owner = RunJournal::open(&path).unwrap();
    let demo = Demo::find("repair-quotes").unwrap();
    let original_key = RequestKey::parse(&"a".repeat(32)).unwrap();
    enqueue(&path, demo, &original_key).unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TRIGGER expire_demo AFTER INSERT ON run_leases
         BEGIN UPDATE run_leases SET expires_at_ms = 0 WHERE generation = NEW.generation; END;",
    )
    .unwrap();
    assert_eq!(
        owner.dispatch_next_demo(&store).unwrap(),
        Some(RunCompletion::Interrupted(1))
    );
    db.execute_batch("DROP TRIGGER expire_demo").unwrap();
    drop(owner);

    let route = "/api/runs/1/retry";
    let key = format!("Idempotency-Key: {}\r\n", "b".repeat(32));
    let readonly = Preview::launch(Some(directory.path()), None);
    let auth = readonly.pair();
    let headers = format!("Origin: {}\r\n{auth}{key}", readonly.origin);
    assert!(
        readonly
            .request("POST", route, &headers)
            .starts_with("HTTP/1.1 503 ")
    );
    let runs: Value =
        serde_json::from_str(body(&readonly.request("GET", "/api/runs", &auth))).unwrap();
    assert_eq!(runs["runs"][0]["status"], "interrupted");
    assert_eq!(runs["runs"][0]["retryable"], false);
    readonly.stop();

    let preview = Preview::start(Some(directory.path()), None, true);
    let auth = preview.pair();
    let origin = format!("Origin: {}\r\n", preview.origin);
    let runs: Value =
        serde_json::from_str(body(&preview.request("GET", "/api/runs", &auth))).unwrap();
    assert_eq!(runs["runs"][0]["retryable"], true);
    let post = |headers: &str, status| {
        let response = preview.request("POST", route, headers);
        assert!(
            response.starts_with(&format!("HTTP/1.1 {status} ")),
            "{response}"
        );
        response
    };
    post(&format!("{origin}{key}"), 401);
    post(&format!("{auth}{key}"), 403);
    post(&format!("{origin}{auth}"), 400);
    let authorized = format!("{origin}{auth}{key}");
    assert!(
        preview
            .request("GET", route, &auth)
            .starts_with("HTTP/1.1 404 ")
    );
    let accepted = post(&authorized, 202);
    assert_eq!(body(&accepted), r#"{"id":"2"}"#);
    assert_eq!(body(&post(&authorized, 202)), body(&accepted));
    post(
        &format!("{origin}{auth}Idempotency-Key: {}\r\n", "c".repeat(32)),
        409,
    );

    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let reply = preview.request("GET", "/api/runs/2/result", &auth);
        if reply.starts_with("HTTP/1.1 200 ") {
            let report: Value = serde_json::from_str(body(&reply)).unwrap();
            assert_eq!(report["template"], "repair-quotes");
            break;
        }
        assert!(reply.starts_with("HTTP/1.1 409 ") && Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    let runs: Value =
        serde_json::from_str(body(&preview.request("GET", "/api/runs", &auth))).unwrap();
    let rows = runs["runs"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["retry_of"], "1");
    assert_eq!(rows[0]["status"], "succeeded");
    assert_eq!(rows[1]["status"], "interrupted");
    assert_eq!(rows[1]["retryable"], false);
    preview.stop();
}

#[tokio::test]
async fn records_a_new_import_and_its_outcome_after_reopening_the_journal() {
    use std::os::unix::fs::PermissionsExt;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let directory = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let socket = directory.path().join("broker.sock");
    let broker = tokio::net::UnixListener::bind(&socket).unwrap();
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600)).unwrap();
    let database = directory.path().join("runs.sqlite3");
    let (_, mut journal) = RunJournal::open_with_imports(&database).unwrap();
    let old_key = "a".repeat(32);
    let active = journal
        .begin(&ImportIdentity {
            key: RequestKey::parse(&old_key).unwrap(),
            format: SalesFormat::Csv,
            source: oouu_core::artifact::ArtifactId::of(b"old"),
        })
        .unwrap();
    journal
        .finish(&active, &ImportCompletion::Unavailable)
        .unwrap();
    drop(journal);

    let mut command = Command::new(env!("CARGO_BIN_EXE_oouu-api"));
    command
        .arg("0")
        .arg(directory.path())
        .args(["--import-socket"])
        .arg(socket)
        .arg("--retain-imports");
    let preview = Preview::spawn(command);
    let auth = preview.pair();
    let read = |path: &str| {
        serde_json::from_str::<Value>(body(&preview.request("GET", path, &auth))).unwrap()
    };
    assert_eq!(read("/api/sales-import")["latest"], old_key);
    assert_eq!(
        read(&format!("/api/sales-import/{old_key}")),
        serde_json::json!({"status":"unavailable", "retry_allowed":true})
    );

    let key = "b".repeat(32);
    let headers = format!(
        "{auth}Origin: {}\r\nContent-Type: application/octet-stream\r\nContent-Length: 3\r\nIdempotency-Key: {key}\r\n",
        preview.origin
    );
    assert!(
        preview
            .request_body("POST", "/api/sales-import/csv", &headers, b"csv")
            .starts_with("HTTP/1.1 202 ")
    );
    let (mut peer, _) = tokio::time::timeout(Duration::from_secs(3), broker.accept())
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(3), peer.read_to_end(&mut Vec::new()))
        .await
        .unwrap()
        .unwrap();
    peer.write_all(b"rejected\n").await.unwrap();
    drop(peer);
    let route = format!("/api/sales-import/{key}");
    let deadline = Instant::now() + Duration::from_secs(3);
    while read(&route)["status"] == "running" {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    preview.stop();
    let (_, journal) = RunJournal::open_with_imports(&database).unwrap();
    let receipt = journal.latest().unwrap().unwrap();
    assert_eq!(receipt.identity.key.as_str(), key);
    assert_eq!(
        receipt.status,
        ImportStatus::Finished(ImportCompletion::Rejected)
    );
}

#[test]
fn read_only_browser_mode_cannot_register_demo_jobs() {
    let directory = tempfile::tempdir().unwrap();
    let preview = Preview::launch(Some(directory.path()), None);
    let auth = preview.pair();
    assert_eq!(
        body(&preview.request("GET", "/api/sales-import", &auth)),
        r#"{"enabled":false}"#
    );
    let origin = format!("Origin: {}\r\n{auth}", preview.origin);
    let refused = preview.request("POST", "/api/sales-import/csv", &origin);
    assert!(refused.starts_with("HTTP/1.1 404 "));
    let response = preview.request("GET", "/api/demos", &auth);
    assert!(response.starts_with("HTTP/1.1 200 "));
    assert_eq!(body(&response), r#"{"demos":[]}"#);
    let response = preview.request(
        "POST",
        "/api/demos/repair-quotes/run",
        &format!(
            "{auth}Origin: {}\r\nIdempotency-Key: {}\r\n",
            preview.origin,
            "a".repeat(32)
        ),
    );
    assert!(response.starts_with("HTTP/1.1 503 "));
    assert!(!directory.path().join("runs.sqlite3").exists());
    preview.stop();
}

#[test]
fn closing_the_launcher_pipe_releases_the_preview_and_its_journal() {
    let directory = tempfile::tempdir().unwrap();
    let report = serde_json::json!({
        "schema_version": 1,
        "storage": {"status": "passed", "details": {"available_bytes": 1024}},
        "docker": {"status": "blocked", "action": "Synthetic fixture"},
    });
    let input = serde_json::to_vec(&report).unwrap();
    for (flags, framed_report) in [
        (&["--run-demos", "--watch-launcher"][..], None),
        (&["--watch-launcher"], None),
        (&["--run-demos", "--watch-launcher"], Some(&input)),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_oouu-api"));
        command
            .arg("0")
            .arg(directory.path())
            .args(flags)
            .stdin(Stdio::piped());
        let mut preview = if let Some(input) = framed_report {
            let mut child = command
                .arg("--setup-report")
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let pipe = child.stdin.as_mut().unwrap();
            pipe.write_all(&(input.len() as u32).to_be_bytes()).unwrap();
            pipe.write_all(input).unwrap();
            let preview = Preview::from_child(child);
            let reply = preview.request("GET", "/api/setup", &preview.pair());
            let setup: Value = serde_json::from_str(body(&reply)).unwrap();
            assert_eq!(setup["report"], report);
            preview
        } else {
            Preview::spawn(command)
        };
        assert!(
            preview
                .request("GET", "/health", "")
                .starts_with("HTTP/1.1 200 ")
        );
        drop(preview.child.stdin.take().unwrap());
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(status) = preview.child.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            assert!(
                Instant::now() < deadline,
                "preview held the journal after launcher exit"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(RunJournal::open(&directory.path().join("runs.sqlite3")).is_ok());
    }
}

fn body(response: &str) -> &str {
    response.split_once("\r\n\r\n").unwrap().1
}

#[test]
fn paired_browser_can_replay_only_verified_reports_for_the_recorded_template() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("runs.sqlite3");
    let store = ArtifactStore::open(directory.path()).unwrap();
    let mut journal = RunJournal::open(&path).unwrap();
    let demo = Demo::find("repair-quotes").unwrap();
    let key = RequestKey::parse(&"a".repeat(32)).unwrap();
    enqueue(&path, demo, &key).unwrap();
    assert!(journal.dispatch_next_demo(&store).unwrap().is_some());
    let wrong = store
        .publish(br#"{"schema_version":1,"template":"family-week","result":{}}"#)
        .unwrap();
    journal
        .begin("repair-quotes", b"fixture")
        .unwrap()
        .finish(RunOutcome::Succeeded(wrong.id))
        .unwrap();
    journal
        .begin("legacy-sales", b"fixture")
        .unwrap()
        .finish(RunOutcome::Failed)
        .unwrap();
    let waiting = RequestKey::parse(&"b".repeat(32)).unwrap();
    enqueue(&path, demo, &waiting).unwrap();
    let preview = Preview::launch(Some(directory.path()), None);
    let route = "/api/runs/1/result";
    assert!(
        preview
            .request("GET", route, "")
            .starts_with("HTTP/1.1 401 ")
    );
    let token = preview.pair();
    let result = preview.request("GET", route, &token);
    assert!(result.starts_with("HTTP/1.1 200 "));
    let report: Value = serde_json::from_str(body(&result)).unwrap();
    assert_eq!(report["template"], "repair-quotes");
    assert_eq!(report["result"]["quotes"][0]["total_minor"], "696000");
    for (id, status) in [(2, 500), (3, 404), (4, 409), (9, 404)] {
        assert!(
            preview
                .request("GET", &format!("/api/runs/{id}/result"), &token)
                .starts_with(&format!("HTTP/1.1 {status} "))
        );
    }
    preview.stop();
}

#[test]
fn serves_health_on_loopback_and_limits_http_headers() {
    let preview = Preview::launch(None, None);
    let response = preview.request("GET", "/health", "");
    assert!(response.starts_with("HTTP/1.1 200 "));
    assert!(response.ends_with(r#"{"status":"ok"}"#));
    assert!(response.contains("cache-control: no-store"));
    let large = preview.request(
        "GET",
        "/health",
        &format!("X-Large: {}\r\n", "x".repeat(9000)),
    );
    assert!(large.starts_with("HTTP/1.1 431 "));
    preview.stop();
}

#[test]
fn pairing_binds_a_one_use_code_to_the_local_origin() {
    let preview = Preview::launch(None, None);
    let path = "/api/session";
    let expect_status = |method, headers: &str, status| {
        let response = preview.request(method, path, headers);
        assert!(response.starts_with(&format!("HTTP/1.1 {status} ")));
    };
    let code_header = format!("Authorization: Bearer {}\r\n", preview.code);
    let same_origin = format!("Origin: {}\r\n", preview.origin);
    let other_origin = format!(
        "http://127.0.0.1:{}",
        preview.address.port().wrapping_add(1)
    );
    expect_status("GET", &code_header, 401);
    for origin in [
        String::new(),
        format!("Origin: {other_origin}\r\n"),
        same_origin.repeat(2),
    ] {
        expect_status("POST", &format!("{origin}{code_header}"), 403);
    }
    let pair = format!("{same_origin}{code_header}");
    expect_status("POST", &format!("{pair}Content-Length: 1\r\n"), 400);
    expect_status("POST", &format!("{pair}{code_header}"), 401);
    let response = preview.request("POST", path, &pair);
    assert!(response.starts_with("HTTP/1.1 200 "));
    assert!(response.contains("cache-control: no-store"));
    let token = body(&response)
        .strip_prefix(r#"{"token":""#)
        .and_then(|value| value.strip_suffix(r#""}"#));
    assert!(token.is_some_and(|token| token.len() == 43 && token != preview.code));
    let auth = format!("Authorization: Bearer {}\r\n", token.unwrap());
    expect_status("GET", &auth, 200);
    expect_status("GET", &format!("Origin: {other_origin}\r\n{auth}"), 403);
    expect_status("POST", &pair, 401);
    expect_status("GET", &code_header, 401);
    preview.stop();
}

#[test]
fn history_and_replay_require_pairing_and_a_verified_completed_run() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let preview = Preview::launch(Some(root), None);
    assert!(
        preview
            .request("GET", "/api/runs", "")
            .starts_with("HTTP/1.1 401 ")
    );
    let auth = preview.pair();
    let get = |path: &str| preview.request("GET", path, &auth);
    assert!(get("/api/runs").starts_with("HTTP/1.1 503 "));

    let artifact = ArtifactStore::open(root)
        .unwrap()
        .publish(REVIEWED_SALES_PREVIEW)
        .unwrap();
    let database = root.join("runs.sqlite3");
    let mut journal = RunJournal::open(&database).unwrap();
    journal
        .begin("public-fixture", b"fixture")
        .unwrap()
        .finish(RunOutcome::Succeeded(artifact.id))
        .unwrap();
    journal
        .begin("failed-fixture", b"fixture")
        .unwrap()
        .finish(RunOutcome::Failed)
        .unwrap();
    let _ = journal.begin("interrupted-fixture", b"fixture").unwrap();
    assert_eq!(journal.recover_interrupted().unwrap(), 1);
    let run = journal.begin("cancelled-fixture", b"fixture").unwrap();
    request_cancellation(&database, 4).unwrap();
    assert!(get("/api/runs").contains(r#""status":"cancelling""#));
    run.finish(RunOutcome::Failed).unwrap();
    let _running = journal.begin("running-fixture", b"fixture").unwrap();

    let response = get("/api/runs");
    assert!(response.starts_with("HTTP/1.1 200 "));
    assert!(response.contains("cache-control: no-store"));
    let history: Value = serde_json::from_str(body(&response)).unwrap();
    let rows = history["runs"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    for (row, status) in
        rows.iter()
            .zip(["running", "cancelled", "interrupted", "failed", "succeeded"])
    {
        assert_eq!(row["status"], status);
    }
    assert_eq!(rows[4]["id"], "1");
    assert_eq!(rows[4]["workflow_id"], "public-fixture");

    let replay = "/api/runs/1/preview";
    assert!(
        preview
            .request("GET", replay, "")
            .starts_with("HTTP/1.1 401 ")
    );
    let response = get(replay);
    assert!(response.starts_with("HTTP/1.1 200 "));
    assert_eq!(body(&response).as_bytes(), REVIEWED_SALES_PREVIEW);
    assert!(get("/api/runs/2/preview").starts_with("HTTP/1.1 409 "));
    for id in [
        "0",
        "-1",
        "01",
        "",
        "9223372036854775808",
        "9",
        "1/../1",
        "1%2F",
    ] {
        assert!(get(&format!("/api/runs/{id}/preview")).starts_with("HTTP/1.1 404 "));
    }
    assert!(get("/api/runs?limit=100").starts_with("HTTP/1.1 404 "));
    std::fs::write(root.join(format!("{}.blob", artifact.id)), b"altered").unwrap();
    assert!(get(replay).starts_with("HTTP/1.1 500 "));
    preview.stop();
}

#[test]
fn invalid_arguments_fail_before_binding() {
    for arguments in [
        vec!["invalid"],
        vec!["0", ".", ".", "extra"],
        vec!["0", ".", "--run-demos", "extra"],
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_oouu-api"))
            .args(arguments)
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
    }
}

#[test]
fn startup_reports_an_occupied_loopback_port_before_pairing() {
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let site = listener.local_addr().unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_oouu-api"))
        .arg(site.port().to_string())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(error.contains(&format!("Could not listen on {site}")));
    assert!(error.contains("choose another port"));
}

#[test]
fn startup_reports_a_busy_or_incompatible_journal_before_pairing() {
    let directory = tempfile::tempdir().unwrap();
    let state = directory.path().join("runs.sqlite3");
    let owner = RunJournal::open(&state).unwrap();
    let startup_error = || {
        let result = Command::new(env!("CARGO_BIN_EXE_oouu-api"))
            .arg("0")
            .arg(directory.path())
            .arg("--run-demos")
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty());
        String::from_utf8(result.stderr).unwrap()
    };
    assert!(startup_error().contains("Another OOUU preview is using this state directory"));
    drop(owner);
    let preview = Preview::start(Some(directory.path()), None, true);
    assert!(
        preview
            .request("GET", "/health", "")
            .starts_with("HTTP/1.1 200 ")
    );
    preview.stop();

    let database = rusqlite::Connection::open(&state).unwrap();
    database.pragma_update(None, "user_version", 99).unwrap();
    assert!(startup_error().contains("journal schema 99"));
    assert_eq!(
        database
            .pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))
            .unwrap(),
        99
    );
}

#[test]
fn cancellation_is_durable_and_requires_an_authenticated_same_origin_post() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("runs.sqlite3");
    let mut journal = RunJournal::open(&database).unwrap();
    let run = journal.begin("public-fixture", b"fixture").unwrap();
    let preview = Preview::launch(Some(directory.path()), None);
    let origin = format!("Origin: {}\r\n", preview.origin);
    let token = preview.pair();
    let authorized = format!("{origin}{token}");
    let path = "/api/runs/1/cancel";
    for (method, headers, expected) in [
        ("POST", token, 403),
        ("POST", origin, 401),
        ("GET", authorized.clone(), 404),
        (
            "POST",
            format!("{authorized}Transfer-Encoding: chunked\r\n"),
            400,
        ),
    ] {
        assert!(
            preview
                .request(method, path, &headers)
                .starts_with(&format!("HTTP/1.1 {expected} "))
        );
    }
    assert!(!run.cancellation_requested().unwrap());
    for _ in 0..2 {
        let response = preview.request("POST", path, &authorized);
        assert!(response.starts_with("HTTP/1.1 202 "));
        assert_eq!(body(&response), r#"{"status":"cancelling"}"#);
    }
    assert!(run.cancellation_requested().unwrap());
    assert_eq!(
        run.finish(RunOutcome::Failed).unwrap(),
        oouu_core::journal::RunCompletion::Cancelled(1)
    );
    assert!(
        preview
            .request("POST", path, &authorized)
            .starts_with("HTTP/1.1 409 ")
    );
    preview.stop();
}

#[test]
fn serves_only_the_bounded_ui_files_with_a_same_origin_policy() {
    let directory = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let root = directory.path();
    let assets = [
        ("/", "index.html", "text/html"),
        ("/app.js", "app.js", "text/javascript"),
        ("/contract.js", "contract.js", "text/javascript"),
        (
            "/model_downloads.js",
            "model_downloads.js",
            "text/javascript",
        ),
        ("/styles.css", "styles.css", "text/css"),
        ("/icons.js", "icons.js", "text/javascript"),
        ("/brand.png", "brand.png", "image/png"),
        ("/task_folder.js", "task_folder.js", "text/javascript"),
        ("/task_schedule.js", "task_schedule.js", "text/javascript"),
        ("/task_activity.js", "task_activity.js", "text/javascript"),
        ("/task_library.js", "task_library.js", "text/javascript"),
        ("/today.js", "today.js", "text/javascript"),
        (
            "/workflow_editor.js",
            "workflow_editor.js",
            "text/javascript",
        ),
    ];
    for (_, name, _) in assets {
        std::fs::write(root.join(name), name.as_bytes()).unwrap();
    }
    std::fs::write(root.join("private.txt"), b"public synthetic fixture").unwrap();
    let preview = Preview::launch(Some(state.path()), Some(root));
    for (path, name, media) in assets {
        let response = preview.request("GET", path, "");
        assert!(response.starts_with("HTTP/1.1 200 "));
        assert!(response.contains(&format!("content-type: {media}")));
        assert!(response.contains("img-src 'self'"));
        assert!(response.contains("content-security-policy: default-src 'none';"));
        assert!(response.contains("frame-ancestors 'none'"));
        assert!(response.contains("cross-origin-resource-policy: same-origin"));
        assert_eq!(body(&response), name);
    }
    for path in [
        "/private.txt",
        "/index.html",
        "/%2e%2e/private.txt",
        "/app.js?raw=1",
    ] {
        assert!(
            preview
                .request("GET", path, "")
                .starts_with("HTTP/1.1 404 ")
        );
    }
    preview.stop();

    let fail_at_startup = || {
        let result = Command::new(env!("CARGO_BIN_EXE_oouu-api"))
            .arg("0")
            .arg(state.path())
            .arg(root)
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
    };
    let script = root.join("app.js");
    std::fs::write(&script, vec![b'x'; 65537]).unwrap();
    fail_at_startup();
    std::fs::remove_file(&script).unwrap();
    std::os::unix::fs::symlink(root.join("private.txt"), script).unwrap();
    fail_at_startup();
}

#[test]
fn paired_editors_round_trip_scripts_and_graphs() {
    let preview = Preview::launch(None, None);
    assert!(
        preview
            .request("GET", "/api/workflows", "")
            .starts_with("HTTP/1.1 401 ")
    );
    let auth = preview.pair();
    let catalog: Value =
        serde_json::from_str(body(&preview.request("GET", "/api/workflows", &auth))).unwrap();
    let source = catalog["templates"][0]["source"].as_str().unwrap();
    let validate = |input: Value, content_type: &str, headers: &str| {
        let json = input.to_string();
        preview.request_body(
            "POST",
            "/api/workflows/validate",
            &format!(
                "Origin: {}\r\n{headers}Content-Type: {content_type}\r\nContent-Length: {}\r\n",
                preview.origin,
                json.len()
            ),
            json.as_bytes(),
        )
    };
    let input = serde_json::json!({"source": source});
    assert!(validate(input.clone(), "application/json", "").starts_with("HTTP/1.1 401 "));
    assert!(validate(input.clone(), "text/plain", &auth).starts_with("HTTP/1.1 415 "));
    let result = validate(input, "application/json", &auth);
    assert!(result.starts_with("HTTP/1.1 200 "));
    let result: Value = serde_json::from_str(body(&result)).unwrap();
    let graph = validate(
        serde_json::json!({"graph": result["graph"]}),
        "application/json",
        &auth,
    );
    assert_eq!(serde_json::from_str::<Value>(body(&graph)).unwrap(), result);
    assert!(
        validate(
            serde_json::json!({"source": "oouu 2"}),
            "application/json",
            &auth
        )
        .starts_with("HTTP/1.1 422 ")
    );
    assert!(
        validate(
            serde_json::json!({"source": "", "graph": result["graph"]}),
            "application/json",
            &auth
        )
        .starts_with("HTTP/1.1 400 ")
    );
    assert!(
        validate(
            serde_json::json!({"source": "z".repeat(70_000)}),
            "application/json",
            &auth
        )
        .starts_with("HTTP/1.1 413 ")
    );
    preview.stop();
}

#[test]
fn spending_headings_require_pairing_and_a_bounded_binary_request() {
    let preview = Preview::launch(None, None);
    let auth = preview.pair();
    let inspect = |data: &[u8], kind: &str, authorization: &str| {
        preview.request_body(
            "POST",
            "/api/workflows/spending-headings",
            &format!(
                "Origin: {}\r\n{authorization}Content-Type: {kind}\r\nContent-Length: {}\r\n",
                preview.origin,
                data.len()
            ),
            data,
        )
    };
    let request = b"Date,Description,Amount\n2026-11-20,Market,-3.25\n";
    assert!(inspect(request, "application/octet-stream", "").starts_with("HTTP/1.1 401 "));
    assert!(inspect(request, "text/plain", &auth).starts_with("HTTP/1.1 415 "));
    let result = inspect(request, "application/octet-stream", &auth);
    assert!(result.starts_with("HTTP/1.1 200 "));
    assert_eq!(
        serde_json::from_str::<Value>(body(&result)).unwrap()["headings"],
        serde_json::json!(["Date", "Description", "Amount"])
    );
    assert!(inspect(b"a,b,b\n", "application/octet-stream", &auth).starts_with("HTTP/1.1 422 "));
}

#[test]
fn saved_tasks_require_pairing_and_can_be_copied_as_templates() {
    let directory = tempfile::tempdir().unwrap();
    let preview = Preview::start(Some(directory.path()), None, true);
    assert!(
        preview
            .request("GET", "/api/tasks", "")
            .starts_with("HTTP/1.1 401 ")
    );
    let auth = preview.pair();
    assert!(
        preview
            .request("GET", "/api/today", "")
            .starts_with("HTTP/1.1 401 ")
    );
    let today = preview.request("GET", "/api/today", &auth);
    assert_eq!(
        serde_json::from_str::<Value>(body(&today)).unwrap(),
        serde_json::json!({"waiting":[],"upcoming":[],"review":[],"dates":[]})
    );
    let nonexistent_review = preview.request(
        "POST",
        "/api/activity/42/review",
        &format!("{auth}Origin: {}\r\nContent-Length: 0\r\n", preview.origin),
    );
    assert!(nonexistent_review.starts_with("HTTP/1.1 404 "));
    let nonexistent_date = preview.request(
        "POST",
        "/api/dates/42/done",
        &format!("{auth}Origin: {}\r\nContent-Length: 0\r\n", preview.origin),
    );
    assert!(nonexistent_date.starts_with("HTTP/1.1 404 "));
    let send = |data: Value| {
        let payload = data.to_string();
        preview.request_body(
            "POST",
            "/api/tasks",
            &format!(
                "{auth}Origin: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
                preview.origin,
                payload.len()
            ),
            payload.as_bytes(),
        )
    };
    let definition = serde_json::json!({
        "title": "Weekly sales report", "description": "Summarize the week", "tags": ["Weekly", "Sales"],
        "source": include_str!("../../../examples/oouu/sales-to-email.oouu"),
    });
    let task =
        send(serde_json::json!({"action":"create", "definition": definition, "template": false}));
    assert!(task.starts_with("HTTP/1.1 200 "));
    let task: Value = serde_json::from_str(body(&task)).unwrap();
    let template = send(serde_json::json!({"action":"copy", "id": task["id"], "template": true}));
    let template: Value = serde_json::from_str(body(&template)).unwrap();
    assert_eq!(template["copied_from"], task["id"]);
    assert_eq!(template["tags"], task["tags"]);
    let conflict = send(
        serde_json::json!({"action":"update", "id": task["id"], "expected": 9999, "definition":definition}),
    );
    assert!(conflict.starts_with("HTTP/1.1 409 "));
    let response = preview.request("GET", "/api/tasks?after=0", &auth);
    let listing: Value = serde_json::from_str(body(&response)).unwrap();
    assert_eq!(listing["tasks"][0], task);
    assert_eq!(listing["templates"][0], template);
    let archive = send(serde_json::json!({"action": "archive", "id": task["id"]}));
    assert!(archive.starts_with("HTTP/1.1 200 "));
    let existing = preview.request("GET", &format!("/api/tasks/{}", task["id"]), &auth);
    assert_eq!(
        serde_json::from_str::<Value>(body(&existing)).unwrap()["archived"],
        true
    );
    preview.stop();
}

#[test]
fn a_paired_task_finds_its_verified_results_in_activity() {
    use oouu_core::journal::library::{Definition, Library};
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("runs.sqlite3");
    drop(RunJournal::open(&path).unwrap());
    let task = Library::new(&path)
        .create(
            Definition {
                title: "Weekly sales".into(),
                description: "".into(),
                tags: vec!["Sales".into()],
                source: include_str!("../../../examples/oouu/sales-to-email.oouu").into(),
            },
            false,
        )
        .unwrap();
    let preview = Preview::start(Some(directory.path()), None, true);
    let auth = preview.pair();
    let post = format!("{auth}Origin: {}\r\n", preview.origin);
    let run = preview.request(
        "POST",
        &format!("/api/tasks/{}/run", task.id),
        &format!("{post}Idempotency-Key: 0123456789abcdef0123456789abcdef\r\n"),
    );
    let run: Value = serde_json::from_str(body(&run)).unwrap();
    let activity = format!("/api/activity/{}", run["id"]);
    assert!(
        preview
            .request("GET", &activity, "")
            .starts_with("HTTP/1.1 401 ")
    );
    let data = include_bytes!("../../../examples/sales-previous.fixture.csv");
    let headers = format!(
        "{post}X-OOUU-Filename: sales%20week.csv\r\nX-OOUU-Remember: false\r\nContent-Length: {}\r\n",
        data.len()
    );
    let files = format!("{activity}/files/orders");
    let too_long = "x".repeat(181);
    for filename in [&*too_long, "invalid%E0.csv", "escaped%"] {
        let headers = format!(
            "{post}X-OOUU-Filename: {filename}\r\nContent-Length: {}\r\n",
            data.len()
        );
        assert!(
            preview
                .request_body("POST", &files, &headers, data)
                .starts_with("HTTP/1.1 400 ")
        );
    }
    let reply = preview.request_body("POST", &files, &headers, data);
    assert!(reply.starts_with("HTTP/1.1 200 "), "{reply}");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let reply: Value =
            serde_json::from_str(body(&preview.request("GET", &activity, &auth))).unwrap();
        if reply["run"]["state"] == "finished" {
            assert_eq!(reply["files"]["orders"], "sales week.csv");
            assert!(
                reply["results"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("MXN 3.50")
            );
            break;
        }
        assert!(Instant::now() < deadline, "{reply}");
        std::thread::sleep(Duration::from_millis(40));
    }
    assert!(
        preview
            .request("GET", "/api/activity?before=100", &auth)
            .starts_with("HTTP/1.1 200 ")
    );
    let second = preview.request(
        "POST",
        &format!("/api/tasks/{}/run", task.id),
        &format!("{post}Idempotency-Key: 1023456789abcdef0123456789abcdef\r\n"),
    );
    let second: Value = serde_json::from_str(body(&second)).unwrap();
    let waiting = preview.request("GET", &format!("/api/activity/{}", second["id"]), &auth);
    let waiting: Value = serde_json::from_str(body(&waiting)).unwrap();
    assert_eq!(waiting["run"]["state"], "waiting");
    assert_eq!(waiting["needs"][0]["name"], "orders");
    preview.stop();
}

#[test]
fn paired_task_controls_validate_repeat_rules_and_preserve_activity_lineage() {
    use oouu_core::journal::library::{Definition, Library};
    use serde_json::json;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("runs.sqlite3");
    drop(RunJournal::open(&path).unwrap());
    let library = Library::new(&path);
    let task = library
        .create(
            Definition {
                title: "Weekly sales".into(),
                description: "Summarize this week".into(),
                tags: vec!["Sales".into()],
                source: include_str!("../../../examples/oouu/sales-to-email.oouu").into(),
            },
            false,
        )
        .unwrap();
    let preview = Preview::start(Some(root.path()), None, true);
    let auth = preview.pair();
    let post = format!("{auth}Origin: {}\r\n", preview.origin);
    let send = |uri: &str, body: Value| {
        let bytes = body.to_string();
        preview.request_body(
            "POST",
            uri,
            &format!(
                "{post}Content-Type: application/json\r\nContent-Length: {}\r\n",
                bytes.len()
            ),
            bytes.as_bytes(),
        )
    };
    let schedule = format!("/api/tasks/{}/schedule", task.id);
    assert!(
        preview
            .request("GET", &schedule, "")
            .starts_with("HTTP/1.1 401 ")
    );
    assert!(
        preview
            .request("GET", "/api/tasks/0/schedule", &auth)
            .starts_with("HTTP/1.1 404 ")
    );
    assert!(
        preview
            .request("GET", &schedule, &auth)
            .contains(r#""schedule":null"#)
    );
    assert!(send(&schedule, json!({"action":"wrong"})).starts_with("HTTP/1.1 400 "));
    let rule = json!({"repeat":{"frequency":"monthly", "day":31}, "time":"08:30", "zone":"UTC"});
    let dates = send(&schedule, json!({"action":"preview", "rule":rule}));
    assert_eq!(
        serde_json::from_str::<Value>(body(&dates)).unwrap()["next"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert!(
        send(
            &schedule,
            json!({"action":"set", "revision":task.revision,"rule":rule})
        )
        .starts_with("HTTP/1.1 200 ")
    );
    assert!(send(&schedule, json!({"action":"pause"})).contains(r#""paused":true"#));
    assert!(send(&schedule, json!({"action":"resume"})).contains(r#""next_at""#));
    let run = library
        .start_run(
            task.id,
            &RequestKey::parse("1234567890abcdef1234567890abcdef").unwrap(),
            7,
        )
        .unwrap();
    let activity = format!("/api/activity/{run}");
    let copy = send(&format!("{activity}/copy"), json!({"template":true}));
    assert_eq!(
        serde_json::from_str::<Value>(body(&copy)).unwrap()["copied_run"],
        run
    );
    assert!(send(&format!("{activity}/delete"), json!({})).starts_with("HTTP/1.1 409 "));
    assert!(send(&format!("{activity}/cancel"), json!({})).contains(r#""cancelled":true"#));
    assert!(send(&format!("{activity}/delete"), json!({})).contains(r#""removed":true"#));
    assert!(
        preview
            .request("GET", &activity, &auth)
            .starts_with("HTTP/1.1 404 ")
    );
    assert!(
        preview
            .request("GET", "/api/activity", &auth)
            .contains(r#""runs":[]"#)
    );
    assert!(
        preview
            .request("GET", "/api/folder", &auth)
            .contains(r#""available":false"#)
    );
    assert!(send("/api/folder", json!({"action":"connect"})).starts_with("HTTP/1.1 422 "));
    assert!(send("/api/folder", json!({"action":"disconnect"})).contains(r#""saved":true"#));
    assert!(
        preview
            .request("GET", &format!("/api/tasks/{}/watch", task.id), &auth)
            .contains(r#""rules":[]"#)
    );
    preview.stop();
}

#[test]
fn task_routes_refuse_unpaired_or_unavailable_workspace_access() {
    let preview = Preview::launch(None, None);
    let auth = preview.pair();
    for route in [
        "/api/tasks",
        "/api/activity",
        "/api/tasks/1/schedule",
        "/api/folder",
    ] {
        assert!(
            preview
                .request("GET", route, "")
                .starts_with("HTTP/1.1 401 ")
        );
        assert!(
            preview
                .request("GET", route, &auth)
                .starts_with("HTTP/1.1 503 ")
        );
    }
    let post = format!("{auth}Origin: {}\r\n", preview.origin);
    for (method, route) in [
        ("GET", "/api/activity?before=0"),
        ("GET", "/api/activity/0"),
        ("GET", "/api/tasks/abc/run"),
        ("GET", "/api/tasks/0/watch"),
        ("GET", "/api/tasks/-1/schedule"),
        ("GET", "/api/runs/01/preview"),
        ("GET", "/api/runs/2a/preview"),
        ("POST", "/api/activity/0/copy"),
        ("POST", "/api/activity/1/files/invalid.port"),
        ("POST", "/api/tasks/0/run"),
        ("PUT", "/api/tasks/1/schedule"),
    ] {
        assert!(
            preview
                .request(method, route, &post)
                .starts_with("HTTP/1.1 404 "),
            "{method} {route}"
        );
    }
    preview.stop();
}
