#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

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
    fn launch() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_oouu-api"))
            .arg("0")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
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
}

#[test]
fn serves_health_on_loopback_and_limits_http_headers() {
    let preview = Preview::launch();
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
    let preview = Preview::launch();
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
    let (_, json) = response.split_once("\r\n\r\n").unwrap();
    let token = json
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
fn invalid_arguments_fail_before_binding() {
    for arguments in [vec!["invalid"], vec!["0", "extra"]] {
        let result = Command::new(env!("CARGO_BIN_EXE_oouu-api"))
            .args(arguments)
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
    }
}
