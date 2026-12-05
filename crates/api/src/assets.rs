use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use hyper::StatusCode;
use hyper::body::Bytes;

use crate::{Reply, response};

const MAX_ASSET_BYTES: u64 = 64 * 1024;
const ASSET_ROUTES: [(&str, &str, &str); 13] = [
    ("/", "index.html", "text/html; charset=utf-8"),
    ("/app.js", "app.js", "text/javascript; charset=utf-8"),
    (
        "/contract.js",
        "contract.js",
        "text/javascript; charset=utf-8",
    ),
    (
        "/model_downloads.js",
        "model_downloads.js",
        "text/javascript; charset=utf-8",
    ),
    ("/styles.css", "styles.css", "text/css; charset=utf-8"),
    ("/icons.js", "icons.js", "text/javascript; charset=utf-8"),
    ("/today.js", "today.js", "text/javascript; charset=utf-8"),
    ("/brand.png", "brand.png", "image/png"),
    (
        "/task_folder.js",
        "task_folder.js",
        "text/javascript; charset=utf-8",
    ),
    (
        "/task_schedule.js",
        "task_schedule.js",
        "text/javascript; charset=utf-8",
    ),
    (
        "/task_activity.js",
        "task_activity.js",
        "text/javascript; charset=utf-8",
    ),
    (
        "/task_library.js",
        "task_library.js",
        "text/javascript; charset=utf-8",
    ),
    (
        "/workflow_editor.js",
        "workflow_editor.js",
        "text/javascript; charset=utf-8",
    ),
];

pub(crate) struct Assets(Vec<(&'static str, &'static str, Bytes)>);

impl Assets {
    pub(crate) fn open(root: &Path) -> io::Result<Self> {
        let mut assets = Vec::with_capacity(ASSET_ROUTES.len());
        for (route, name, mime) in ASSET_ROUTES {
            let path = root.join(name);
            if !fs::symlink_metadata(&path)?.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid UI asset",
                ));
            }
            let mut bytes = Vec::new();
            File::open(path)?
                .take(MAX_ASSET_BYTES + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_ASSET_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "UI asset exceeds 64 KiB",
                ));
            }
            assets.push((route, mime, Bytes::from(bytes)));
        }
        Ok(Self(assets))
    }

    pub(crate) fn get(&self, route: &str) -> Option<Reply> {
        self.0
            .iter()
            .find(|(path, _, _)| *path == route)
            .map(|(_, mime, bytes)| response(StatusCode::OK, mime, bytes.clone()))
    }
}
