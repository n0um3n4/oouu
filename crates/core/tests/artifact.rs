use std::fs;
use std::io::ErrorKind;
use std::thread;

use oouu_core::artifact::ArtifactStore;

const CONTENT: &[u8] = b"abc";
const BLOB: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad.blob";

#[test]
fn concurrent_publishers_share_one_verified_blob() {
    let directory = tempfile::tempdir().unwrap();
    let store = ArtifactStore::open(directory.path()).unwrap();
    thread::scope(|scope| {
        let other = scope.spawn(|| store.publish(CONTENT).unwrap());
        let artifact = store.publish(CONTENT).unwrap();
        assert_eq!(artifact, other.join().unwrap());
        assert_eq!(format!("{}.blob", artifact.id), BLOB);
        assert_eq!(artifact.byte_len, 3);
    });
    assert_eq!(fs::read(directory.path().join(BLOB)).unwrap(), CONTENT);
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[test]
fn conflicts_never_replace_an_existing_path() {
    let directory = tempfile::tempdir().unwrap();
    let store = ArtifactStore::open(directory.path()).unwrap();
    let target = directory.path().join(BLOB);
    for contents in [b"wrong".as_slice(), b"xyz"] {
        fs::write(&target, contents).unwrap();
        assert_eq!(
            store.publish(CONTENT).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(fs::read(&target).unwrap(), contents);
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}

#[test]
fn rejects_invalid_root_and_accepts_the_size_limit_inclusively() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("file");
    fs::write(&file, b"").unwrap();
    assert_eq!(
        ArtifactStore::open(&file).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    let store = ArtifactStore::open(directory.path()).unwrap();
    assert_eq!(store.publish(&vec![0; 65_536]).unwrap().byte_len, 65_536);
    assert_eq!(
        store.publish(&vec![0; 65_537]).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
}

#[test]
fn reopens_by_canonical_id_and_rejects_invalid_storage() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join(BLOB);
    let id = BLOB.strip_suffix(".blob").unwrap().parse().unwrap();
    let reopened = ArtifactStore::open(directory.path()).unwrap();
    assert_eq!(reopened.read(id).unwrap_err().kind(), ErrorKind::NotFound);
    for invalid in [
        "../abc".to_owned(),
        "z".repeat(64),
        "A".repeat(64),
        format!("{}{BLOB}", "a".repeat(64)),
        format!("{}é", "a".repeat(62)),
    ] {
        assert_eq!(
            invalid
                .parse::<oouu_core::artifact::ArtifactId>()
                .unwrap_err()
                .kind(),
            ErrorKind::InvalidInput,
        );
    }

    fs::write(&target, CONTENT).unwrap();
    assert_eq!(reopened.read(id).unwrap(), CONTENT);
    fs::write(&target, b"xyz").unwrap();
    assert_eq!(
        reopened.read(id).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    fs::write(&target, vec![0; 65_537]).unwrap();
    assert_eq!(
        reopened.read(id).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    fs::remove_file(&target).unwrap();
    fs::create_dir(&target).unwrap();
    assert_eq!(
        reopened.read(id).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
}

#[test]
fn refuses_to_open_a_document_store_over_a_file_and_checks_large_input_bytes() {
    let root = tempfile::tempdir().unwrap();
    let input_path = root.path().join("task-inputs");
    std::fs::write(&input_path, b"synthetic placeholder").unwrap();
    assert!(ArtifactStore::open_snapshots(root.path()).is_err());
    std::fs::remove_file(input_path).unwrap();
    let inputs = ArtifactStore::open_snapshots(root.path()).unwrap();
    let bytes = vec![1; 1024 * 1024];
    let id = inputs.publish(&bytes).unwrap().id;
    assert_eq!(inputs.read(id).unwrap(), bytes);
    assert!(inputs.publish(&vec![0; 1024 * 1024 + 1]).is_err());
    std::fs::write(
        root.path().join("task-inputs").join(format!("{id}.blob")),
        vec![0; 1024 * 1024 + 1],
    )
    .unwrap();
    assert!(inputs.read(id).is_err());
}
