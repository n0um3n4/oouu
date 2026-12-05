//! Fixed model-catalog requests on a private Unix socket.

use std::io;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::PathBuf;
use std::time::Duration;

use oouu_core::model_candidate::CpuCandidate;
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::time::timeout;

#[derive(Clone)]
pub(crate) struct ModelBroker(pub(crate) PathBuf);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Storage {
    available_bytes: u64,
}

impl ModelBroker {
    pub(crate) async fn free_bytes(&self) -> io::Result<u64> {
        let reply = timeout(Duration::from_secs(4), self.request("storage\n", 128)).await??;
        Ok(serde_json::from_slice::<Storage>(&reply)?.available_bytes)
    }

    pub(crate) async fn download(&self, kind: CpuCandidate) -> io::Result<i32> {
        let request = format!("{} {}\n", kind.cli_name(), kind.manifest_digest());
        let reply = self.request(&request, 3).await?;
        let status = std::str::from_utf8(&reply)
            .ok()
            .and_then(|text| text.strip_suffix('\n'))
            .and_then(|text| text.parse().ok())
            .ok_or_else(|| io::Error::other("Invalid model transfer receipt."))?;
        Ok(status)
    }

    async fn request(&self, command: &str, limit: u64) -> io::Result<Vec<u8>> {
        let socket = std::fs::symlink_metadata(&self.0)?;
        let directory = std::fs::symlink_metadata(self.0.parent().unwrap_or(&self.0))?;
        if !directory.is_dir()
            || directory.permissions().mode() & 0o077 != 0
            || !socket.file_type().is_socket()
            || socket.permissions().mode() & 0o077 != 0
        {
            return Err(io::Error::other(
                "Model downloads require a private socket.",
            ));
        }
        let mut stream = UnixStream::connect(&self.0).await?;
        stream.write_all(command.as_bytes()).await?;
        let mut reply = Vec::new();
        stream.take(limit + 1).read_to_end(&mut reply).await?;
        if reply.len() as u64 > limit {
            return Err(io::Error::other(
                "The model transfer receipt was too large.",
            ));
        }
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::UnixListener;

    #[tokio::test]
    async fn requires_a_private_socket_and_bounded_typed_responses() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("models.sock");
        let broker = ModelBroker(path.clone());
        assert!(broker.free_bytes().await.is_err());
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let server = UnixListener::bind(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(broker.free_bytes().await.is_err());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(broker.free_bytes().await.is_err());
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let alternate = root.path().join("alias.sock");
        std::os::unix::fs::symlink(&path, &alternate).unwrap();
        assert!(ModelBroker(alternate).free_bytes().await.is_err());
        let alternate = root.path().join("alias");
        std::os::unix::fs::symlink(root.path(), &alternate).unwrap();
        assert!(
            ModelBroker(alternate.join("models.sock"))
                .free_bytes()
                .await
                .is_err()
        );
        let kind = CpuCandidate::Small;
        let pin = kind.manifest_digest();
        let plan = [
            (
                "storage\n".to_owned(),
                "{\"available_bytes\":100}".to_owned(),
            ),
            (format!("{} {pin}\n", kind.cli_name()), "14\n".to_owned()),
            (format!("{} {pin}\n", kind.cli_name()), "14xx\n".to_owned()),
            (format!("{} {pin}\n", kind.cli_name()), "??\n".to_owned()),
        ];
        let worker = tokio::spawn(async move {
            for (request, reply) in plan {
                let (mut connection, _) = server.accept().await.unwrap();
                let mut received = vec![0; request.len()];
                connection.read_exact(&mut received).await.unwrap();
                assert_eq!(received, request.as_bytes());
                connection.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        assert_eq!(broker.free_bytes().await.unwrap(), 100);
        assert_eq!(broker.download(kind).await.unwrap(), 14);
        assert!(broker.download(kind).await.is_err());
        assert!(broker.download(kind).await.is_err());
        worker.await.unwrap();
    }
}
