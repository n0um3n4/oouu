//! Loopback HTTP entry point for the developer preview.

mod assets;
mod demo_worker;
mod history;
mod library;
#[cfg(unix)]
mod model_broker;
mod model_downloads;
mod sales_import;
mod session;
mod setup;
mod task_activity;
mod task_runner;
mod task_schedules;
mod watched_folder;
mod workflows;

use std::convert::Infallible;
use std::error::Error;
use std::io::{self, Read};
use std::net::Ipv4Addr;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use assets::Assets;
use demo_worker::DemoWorker;
use history::{History, RunOperation};
use http_body_util::Full;
use hyper::body::{Body, Bytes};
use hyper::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_SECURITY_POLICY, CONTENT_TYPE, HOST,
    HeaderName, HeaderValue, ORIGIN, REFERRER_POLICY, TRANSFER_ENCODING, WWW_AUTHENTICATE,
    X_CONTENT_TYPE_OPTIONS,
};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{HeaderMap, Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use oouu_core::journal::{JournalError, RunJournal, library::Library};
use sales_import::{ImportRequest, SalesImports};
use session::Session;
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, oneshot};
use tokio::time::timeout;

const MAX_CONNECTIONS: usize = 16;
const REQUEST_DEADLINE: Duration = Duration::from_secs(5);

type Reply = Response<Full<Bytes>>;

struct LocalService {
    authority: String,
    origin: String,
    session: Session,
    history: Option<Arc<History>>,
    library: Option<Library>,
    tasks: Option<task_runner::TaskState>,
    assets: Option<Assets>,
    imports: Option<Arc<SalesImports>>,
    setup: Option<setup::PreparedSetup>,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run_preview().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", preview_error(error.as_ref()));
            ExitCode::FAILURE
        }
    }
}

async fn run_preview() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args_os().skip(1).peekable();
    let port = match arguments.next() {
        Some(port) => port.to_str().ok_or("invalid port")?.parse()?,
        None => 8787,
    };
    let directory = arguments.next();
    const USAGE: &str = "usage: oouu-api [port] [artifact-directory] [ui-directory] [--run-demos] [--import-socket PATH] [--watch-launcher] [--retain-imports] [--setup-report] [--packaged]";
    let ui = arguments.next_if(|arg| {
        arg != "--run-demos"
            && arg != "--import-socket"
            && arg != "--watch-launcher"
            && arg != "--retain-imports"
            && arg != "--setup-report"
            && arg != "--packaged"
    });
    let demos = arguments.next_if(|arg| arg == "--run-demos").is_some();
    let mut imports = if arguments.next_if(|arg| arg == "--import-socket").is_some() {
        Some(SalesImports::open(Path::new(
            &arguments.next().ok_or(USAGE)?,
        ))?)
    } else {
        None
    };
    let watch_launcher = arguments.next_if(|arg| arg == "--watch-launcher").is_some();
    let retain_imports = arguments.next_if(|arg| arg == "--retain-imports").is_some();
    let read_setup = arguments.next_if(|arg| arg == "--setup-report").is_some();
    let packaged = arguments.next_if(|arg| arg == "--packaged").is_some();
    if arguments.next().is_some() {
        return Err(USAGE.into());
    }
    let setup = read_setup
        .then(|| {
            let source = io::stdin().lock();
            if watch_launcher {
                setup::prepare_framed(source)
            } else {
                setup::prepare(source)
            }
        })
        .transpose()?;
    #[cfg(unix)]
    let setup = if packaged && setup.is_none() {
        setup::prepare_packaged(
            std::env::var_os("OOUU_MODEL_SOCKET").map(std::path::PathBuf::from),
            Path::new("/models"),
        )
        .await?
    } else {
        setup
    };
    let root = directory.as_deref().map(Path::new);
    let assets = ui
        .as_ref()
        .map(|path| Assets::open(Path::new(path)))
        .transpose()?;
    let (session, pairing_code) = Session::new(Instant::now())?;
    let owner = if demos || retain_imports {
        let root = root.ok_or(USAGE)?;
        let journal = if retain_imports {
            let imports = imports.as_mut().ok_or(USAGE)?;
            let (journal, receipts) = RunJournal::open_with_imports(&retained_journal_path(root)?)?;
            imports.retain(receipts)?;
            journal
        } else {
            RunJournal::open(&root.join("runs.sqlite3"))?
        };
        Some((root, journal))
    } else {
        None
    };
    let worker = owner
        .filter(|_| demos)
        .map(|(root, journal)| DemoWorker::start(root, journal))
        .transpose()?;
    let history = root
        .map(|path| History::open(path, worker.as_ref().map(DemoWorker::queue)))
        .transpose()?
        .map(Arc::new);
    let imports = imports.map(Arc::new);
    let tasks = root
        .filter(|_| worker.is_some())
        .map(task_runner::TaskState::open)
        .transpose()?;
    let task_worker = tasks
        .clone()
        .map(|tasks| task_runner::TaskRunner::start(tasks, imports.clone()))
        .transpose()?;
    let listener = Listener::open(port, packaged).await?;
    let authority = format!("127.0.0.1:{}", listener.port(port)?);
    let origin = format!("http://{authority}");
    println!("{origin}");
    println!("Pairing code {pairing_code}");
    let service = Arc::new(LocalService {
        authority,
        origin,
        session,
        history,
        library: root
            .filter(|_| worker.is_some())
            .map(|root| Library::new(&root.join("runs.sqlite3"))),
        assets,
        imports,
        tasks,
        setup,
    });
    let result = tokio::select! {
        result = serve(listener, service) => result,
        result = tokio::signal::ctrl_c() => result,
        result = launcher_closed(watch_launcher) => result,
    };
    if let Some(task_worker) = task_worker {
        task_worker.shutdown().await?;
    }
    if let Some(worker) = worker {
        worker.shutdown().await?;
    }
    result?;
    Ok(())
}

fn preview_error(error: &(dyn Error + 'static)) -> String {
    match error.downcast_ref::<JournalError>() {
        Some(journal) if journal.is_storage_exhausted() => {
            "Free space on the filesystem where OOUU saves state, then start the preview again.".into()
        }
        Some(JournalError::WriterActive) => {
            "Another OOUU preview is using this state directory. Close it or choose a different directory.".into()
        }
        Some(JournalError::UnsupportedSchema(version)) => format!(
            "This state directory uses journal schema {version}. Choose a compatible OOUU version or a different directory."
        ),
        Some(JournalError::WalUnavailable) => {
            "Choose a local state directory that supports SQLite WAL.".into()
        }
        Some(JournalError::InvalidRecord) => {
            "OOUU could not verify the saved state. Restore a verified state copy or choose a new directory.".into()
        }
        Some(JournalError::Sql(_) | JournalError::Io(_)) => {
            format!("Could not open or update OOUU state. Check the state directory and its permissions. {error}")
        }
        _ => error.to_string(),
    }
}

#[test]
fn preview_explains_storage_and_verification_failures() {
    for (error, advice) in [
        (
            JournalError::from(io::Error::from(io::ErrorKind::StorageFull)),
            "Free space",
        ),
        (
            JournalError::from(io::Error::from(io::ErrorKind::PermissionDenied)),
            "permissions",
        ),
        (JournalError::WalUnavailable, "supports SQLite WAL"),
        (JournalError::InvalidRecord, "Restore a verified state copy"),
    ] {
        assert!(preview_error(&error).contains(advice));
    }
}

fn retained_journal_path(root: &Path) -> io::Result<std::path::PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let directory = std::fs::symlink_metadata(root)?;
        if directory.is_dir() && directory.permissions().mode() & 0o077 == 0 {
            return Ok(root.canonicalize()?.join("runs.sqlite3"));
        }
    }
    let _ = root;
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "retained imports require a private state directory",
    ))
}

#[cfg(all(test, unix))]
#[test]
fn retained_imports_refuse_public_state_and_non_directory_paths() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().unwrap();
    std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        retained_journal_path(directory.path()).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    let file = tempfile::NamedTempFile::new_in(directory.path()).unwrap();
    assert_eq!(
        retained_journal_path(file.path()).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
}

async fn launcher_closed(watch: bool) -> io::Result<()> {
    if !watch {
        return std::future::pending().await;
    }
    let (ended, event) = oneshot::channel();
    // A dedicated thread can block on the private pipe without holding the async runtime open.
    std::thread::Builder::new().spawn(move || {
        let _ = io::stdin().read(&mut [0]);
        let _ = ended.send(());
    })?;
    let _ = event.await;
    Ok(())
}

enum Listener {
    Loopback(TcpListener),
    #[cfg(unix)]
    Packaged(tokio::net::UnixListener),
}

impl Listener {
    async fn open(port: u16, packaged: bool) -> io::Result<Self> {
        if !packaged {
            return TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await.map(Self::Loopback)
                .map_err(|error| io::Error::new(error.kind(), format!(
                    "Could not listen on 127.0.0.1:{port}. Check loopback access or choose another port. {error}"
                )));
        }
        #[cfg(unix)]
        {
            Self::open_packaged(Path::new("/web/browser.sock")).await
        }
        #[cfg(not(unix))]
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Use a packaged Linux preview.",
        ))
    }

    #[cfg(unix)]
    async fn open_packaged(path: &Path) -> io::Result<Self> {
        use std::os::unix::fs::{FileTypeExt, PermissionsExt};
        use tokio::net::{UnixListener, UnixStream};
        match std::fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_type().is_socket() => {
                match UnixStream::connect(path).await {
                    Ok(_) => {
                        return Err(io::Error::new(
                            io::ErrorKind::AddrInUse,
                            "The packaged browser is already open.",
                        ));
                    }
                    Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                        std::fs::remove_file(path)?
                    }
                    Err(error) => return Err(error),
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Invalid packaged socket.",
                ));
            }
            Err(error) => return Err(error),
        }
        let listener = UnixListener::bind(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(Self::Packaged(listener))
    }

    fn port(&self, _selected: u16) -> io::Result<u16> {
        match self {
            Self::Loopback(listener) => Ok(listener.local_addr()?.port()),
            #[cfg(unix)]
            Self::Packaged(_) => Ok(_selected),
        }
    }
}

async fn serve(listener: Listener, service: Arc<LocalService>) -> io::Result<()> {
    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        match &listener {
            Listener::Loopback(listener) => {
                let (stream, _) = listener.accept().await?;
                accept(stream, &service, &connections);
            }
            #[cfg(unix)]
            Listener::Packaged(listener) => {
                let (stream, _) = listener.accept().await?;
                accept(stream, &service, &connections);
            }
        }
    }
}

fn accept<T>(stream: T, service: &Arc<LocalService>, connections: &Arc<Semaphore>)
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let Ok(permit) = connections.clone().try_acquire_owned() else {
        return;
    };
    let service = service.clone();
    tokio::spawn(async move {
        let _permit = permit;
        let service = service_fn(move |request| {
            let service = service.clone();
            async move { Ok::<_, Infallible>(service.handle(request).await) }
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

impl LocalService {
    async fn handle<B>(&self, request: Request<B>) -> Reply
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn Error + Send + Sync>>,
    {
        let headers = request.headers();
        if !single_header_is(headers, HOST, &self.authority) || request.uri().authority().is_some()
        {
            return json(StatusCode::FORBIDDEN, r#"{"error":"invalid host"}"#);
        }
        let same_origin = single_header_is(headers, ORIGIN, &self.origin);
        if (request.method() == Method::POST || headers.contains_key(ORIGIN)) && !same_origin {
            return json(StatusCode::FORBIDDEN, r#"{"error":"invalid origin"}"#);
        }
        let now = Instant::now();
        let path = request.uri().path_and_query().map(|value| value.as_str());
        if let Some(action) = path.and_then(|path| ImportRequest::parse(request.method(), path)) {
            if !bearer(headers).is_some_and(|token| self.session.authorizes(token, now)) {
                return unauthorized();
            }
            return match (action, &self.imports) {
                (ImportRequest::Availability, Some(imports)) => imports.availability().await,
                (ImportRequest::Availability, None) => json(StatusCode::OK, r#"{"enabled":false}"#),
                (ImportRequest::Receipt(id), Some(imports)) => imports.receipt(id).await,
                (ImportRequest::Upload(format), Some(imports)) => {
                    imports.upload(format, request).await
                }
                _ => not_found(),
            };
        }
        if let Some(action) =
            path.and_then(|path| workflows::WorkflowRequest::parse(request.method(), path))
        {
            if !bearer(headers).is_some_and(|token| self.session.authorizes(token, now)) {
                return unauthorized();
            }
            return action.reply(request).await;
        }
        if let Some(action) =
            path.and_then(|path| library::LibraryRequest::parse(request.method(), path))
        {
            if !bearer(headers).is_some_and(|token| self.session.authorizes(token, now)) {
                return unauthorized();
            }
            return match &self.library {
                Some(library) => action.reply(library.clone(), request).await,
                None => library::unavailable(),
            };
        }
        if let Some(action) =
            path.and_then(|path| task_activity::ActivityRequest::parse(request.method(), path))
        {
            if !bearer(headers).is_some_and(|token| self.session.authorizes(token, now)) {
                return unauthorized();
            }
            return match &self.tasks {
                Some(tasks) => action.reply(tasks.clone(), request).await,
                None => library::unavailable(),
            };
        }
        if let Some(action) =
            path.and_then(|path| task_schedules::ScheduleRequest::parse(request.method(), path))
        {
            if !bearer(headers).is_some_and(|token| self.session.authorizes(token, now)) {
                return unauthorized();
            }
            return match &self.library {
                Some(library) => action.reply(library.clone(), request).await,
                None => library::unavailable(),
            };
        }
        if let Some(action) =
            path.and_then(|path| watched_folder::FolderRequest::parse(request.method(), path))
        {
            if !bearer(headers).is_some_and(|token| self.session.authorizes(token, now)) {
                return unauthorized();
            }
            return match &self.tasks {
                Some(tasks) => action.reply(tasks.clone(), request).await,
                None => library::unavailable(),
            };
        }
        if request.method() == Method::POST
            && (headers.contains_key(TRANSFER_ENCODING)
                || (headers.contains_key(CONTENT_LENGTH)
                    && !single_header_is(headers, CONTENT_LENGTH, "0")))
        {
            return json(StatusCode::BAD_REQUEST, r#"{"error":"unexpected body"}"#);
        }
        if request.method() == Method::GET && request.uri() == "/health" {
            return json(StatusCode::OK, r#"{"status":"ok"}"#);
        }
        if let Some(path) = path.and_then(|path| path.strip_prefix("/api/model-downloads/")) {
            if !bearer(headers).is_some_and(|token| self.session.authorizes(token, now)) {
                return unauthorized();
            }
            return self
                .setup
                .as_ref()
                .and_then(|setup| setup.downloads.as_ref())
                .map_or_else(not_found, |downloads| {
                    downloads.reply(request.method(), path)
                });
        }
        if request.method() == Method::GET
            && let Some((assets, path)) = self.assets.as_ref().zip(path)
            && let Some(response) = assets.get(path)
        {
            return response;
        }
        match (request.method(), path) {
            (&Method::POST, Some("/api/session")) => {
                match bearer(headers).and_then(|candidate| self.session.redeem(candidate, now)) {
                    // The token alphabet is ASCII Base64url.
                    Some(token) => json(StatusCode::OK, format!(r#"{{"token":"{token}"}}"#)),
                    None => unauthorized(),
                }
            }
            (&Method::GET, Some("/api/session")) => {
                if bearer(headers).is_some_and(|token| self.session.authorizes(token, now)) {
                    json(StatusCode::OK, r#"{"status":"paired"}"#)
                } else {
                    unauthorized()
                }
            }
            (&Method::GET, Some("/api/setup")) => {
                if !bearer(headers).is_some_and(|token| self.session.authorizes(token, now)) {
                    return unauthorized();
                }
                let body = self
                    .setup
                    .as_ref()
                    .map(|setup| setup.body.clone())
                    .unwrap_or_else(|| Bytes::from_static(br#"{"report":null}"#));
                json(StatusCode::OK, body)
            }
            (method, Some(path)) => {
                let key = single_header(headers, HeaderName::from_static("idempotency-key"))
                    .and_then(|value| value.to_str().ok());
                let Some(operation) = RunOperation::parse(method, path, key) else {
                    return not_found();
                };
                if !bearer(headers).is_some_and(|token| self.session.authorizes(token, now)) {
                    return unauthorized();
                }
                match &self.history {
                    Some(history) => history.execute(operation).await,
                    None => history::unavailable(),
                }
            }
            _ => not_found(),
        }
    }
}

fn single_header_is(headers: &HeaderMap, name: HeaderName, expected: &str) -> bool {
    single_header(headers, name).is_some_and(|value| value == expected)
}

fn single_header(headers: &HeaderMap, name: HeaderName) -> Option<&HeaderValue> {
    let all = headers.get_all(name);
    let mut values = all.iter();
    let first = values.next()?;
    values.next().is_none().then_some(first)
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let (scheme, token) = single_header(headers, AUTHORIZATION)?
        .to_str()
        .ok()?
        .split_once(' ')?;
    scheme.eq_ignore_ascii_case("Bearer").then_some(token)
}

fn not_found() -> Reply {
    json(StatusCode::NOT_FOUND, r#"{"error":"not found"}"#)
}

fn unauthorized() -> Reply {
    let mut response = json(
        StatusCode::UNAUTHORIZED,
        r#"{"error":"authorization required"}"#,
    );
    response
        .headers_mut()
        .insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    response
}

fn json(status: StatusCode, body: impl Into<Bytes>) -> Reply {
    response(status, "application/json", body)
}

fn response(status: StatusCode, mime: &'static str, body: impl Into<Bytes>) -> Reply {
    let mut response = Response::new(Full::new(body.into()));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(mime));
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
        .headers_mut()
        .insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response
        .headers_mut()
        .insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    response.headers_mut().insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
    response.headers_mut().insert(
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self'; \
             form-action 'none'; base-uri 'none'; frame-ancestors 'none'",
        ),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_accepts_a_single_loopback_authority() {
        let authority = "127.0.0.1:8787";
        let service = LocalService {
            authority: authority.into(),
            origin: format!("http://{authority}"),
            session: Session::new(Instant::now()).unwrap().0,
            history: None,
            library: None,
            tasks: None,
            assets: None,
            imports: None,
            setup: None,
        };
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
                service
                    .handle(request.body(Full::new(Bytes::new())).unwrap())
                    .await
                    .status(),
                expected
            );
        }
    }
}

#[cfg(all(test, unix))]
#[tokio::test]
async fn packaged_browser_only_replaces_stale_private_socket() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("browser.sock");
    std::fs::write(&path, b"synthetic").unwrap();
    assert!(
        matches!(Listener::open_packaged(&path).await, Err(error) if error.kind() == io::ErrorKind::InvalidData)
    );
    std::fs::remove_file(&path).unwrap();
    let listener = Listener::open_packaged(&path).await.unwrap();
    assert_eq!(listener.port(8787).unwrap(), 8787);
    assert_eq!(
        std::fs::symlink_metadata(&path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert!(
        matches!(Listener::open_packaged(&path).await, Err(error) if error.kind() == io::ErrorKind::AddrInUse)
    );
    drop(listener);
    std::fs::remove_file(&path).unwrap();
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
    // A child forked by another test can briefly inherit the socket before exec.
    let closed = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match tokio::net::UnixStream::connect(&path).await {
                Ok(_) => tokio::time::sleep(Duration::from_millis(25)).await,
                Err(error) => break error,
            }
        }
    })
    .await
    .expect("the test socket should close");
    assert_eq!(closed.kind(), io::ErrorKind::ConnectionRefused);
    Listener::open_packaged(&path)
        .await
        .expect("recover a stale socket");
}
