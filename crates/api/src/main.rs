//! Loopback HTTP entry point for the developer preview.

use std::convert::Infallible;
use std::error::Error;
use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::header::{CACHE_CONTROL, CONTENT_TYPE, HOST, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::time::timeout;

const MAX_CONNECTIONS: usize = 16;
const REQUEST_DEADLINE: Duration = Duration::from_secs(5);

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args_os().skip(1);
    let port = match arguments.next() {
        Some(port) if arguments.next().is_none() => port.to_str().ok_or("invalid port")?.parse()?,
        None => 8787,
        _ => return Err("usage: oouu-api [port]".into()),
    };
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    let authority = Arc::new(listener.local_addr()?.to_string());
    println!("http://{authority}");
    tokio::select! {
        result = serve(listener, authority) => result?,
        result = tokio::signal::ctrl_c() => result?,
    }
    Ok(())
}

async fn serve(listener: TcpListener, authority: Arc<String>) -> io::Result<()> {
    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let (stream, _) = listener.accept().await?;
        let Ok(permit) = connections.clone().try_acquire_owned() else {
            continue;
        };
        let authority = authority.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let service = service_fn(move |request| {
                let response = health(request, &authority);
                async { Ok::<_, Infallible>(response) }
            });
            let mut http = http1::Builder::new();
            http.keep_alive(false).max_header_size(8192);
            let _ = timeout(
                REQUEST_DEADLINE,
                http.serve_connection(TokioIo::new(stream), service),
            )
            .await;
        });
    }
}

fn health<B>(request: Request<B>, authority: &str) -> Response<Full<Bytes>> {
    let host = request.headers().get_all(HOST);
    let mut hosts = host.iter();
    let (status, body) = if hosts.next().is_none_or(|value| value != authority)
        || hosts.next().is_some()
        || request.uri().authority().is_some()
    {
        (StatusCode::FORBIDDEN, r#"{"error":"invalid host"}"#)
    } else if request.method() == Method::GET && request.uri() == "/health" {
        (StatusCode::OK, r#"{"status":"ok"}"#)
    } else {
        (StatusCode::NOT_FOUND, r#"{"error":"not found"}"#)
    };
    let mut response = Response::new(Full::new(Bytes::from_static(body.as_bytes())));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_accepts_a_single_loopback_authority() {
        let authority = "127.0.0.1:8787";
        for (uri, hosts, expected) in [
            ("/health", vec![authority], StatusCode::OK),
            ("/unknown", vec![authority], StatusCode::NOT_FOUND),
            ("/health", vec![], StatusCode::FORBIDDEN),
            ("/health", vec!["other.example"], StatusCode::FORBIDDEN),
            ("/health", vec![authority, authority], StatusCode::FORBIDDEN),
            (
                "http://example.invalid/health",
                vec![authority],
                StatusCode::FORBIDDEN,
            ),
        ] {
            let mut request = Request::builder().uri(uri);
            for host in hosts {
                request = request.header(HOST, host);
            }
            assert_eq!(
                health(request.body(()).unwrap(), authority).status(),
                expected
            );
        }
    }
}
