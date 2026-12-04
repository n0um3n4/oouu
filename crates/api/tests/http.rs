#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Preview(Child);

impl Drop for Preview {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn serves_health_on_loopback_and_limits_http_headers() {
    let mut preview = Preview(
        Command::new(env!("CARGO_BIN_EXE_oouu-api"))
            .arg("0")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut url = String::new();
    BufReader::new(preview.0.stdout.take().unwrap())
        .read_line(&mut url)
        .unwrap();
    let address: SocketAddr = url.trim().strip_prefix("http://").unwrap().parse().unwrap();
    assert_eq!(address.ip(), Ipv4Addr::LOCALHOST);

    let request = |headers: &str| {
        let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        write!(
            stream,
            "GET /health HTTP/1.1\r\nHost: {address}\r\n{headers}\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    };
    let response = request("");
    assert!(response.starts_with("HTTP/1.1 200 "));
    assert!(response.ends_with(r#"{"status":"ok"}"#));
    assert!(response.contains("cache-control: no-store"));
    let large = request(&format!("X-Large: {}\r\n", "x".repeat(9000)));
    assert!(large.starts_with("HTTP/1.1 431 "));
    assert!(
        Command::new("kill")
            .args(["-INT", &preview.0.id().to_string()])
            .status()
            .unwrap()
            .success()
    );
    assert!(preview.0.wait().unwrap().success());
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
