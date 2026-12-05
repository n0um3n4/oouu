//! Local observations for the Linux CPU preview.

use std::env::consts::{ARCH, OS};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use serde::Serialize;

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum VisibleCgroupMemory {
    Unknown,
    NoVisibleLimit,
    Limited { headroom_bytes: u64 },
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct MemoryObservations {
    pub proc_available_bytes: Option<u64>,
    pub visible_cgroup: VisibleCgroupMemory,
}

#[derive(Debug, Serialize)]
pub struct HardwareObservations {
    pub os: &'static str,
    pub architecture: &'static str,
    pub memory: MemoryObservations,
}

pub fn observe_local_hardware() -> HardwareObservations {
    HardwareObservations {
        os: OS,
        architecture: ARCH,
        memory: observe_linux_memory(),
    }
}

pub fn observe_linux_memory() -> MemoryObservations {
    #[cfg(target_os = "linux")]
    {
        observe(Path::new("/proc"), Path::new("/sys/fs/cgroup"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        MemoryObservations {
            proc_available_bytes: None,
            visible_cgroup: VisibleCgroupMemory::Unknown,
        }
    }
}

fn observe(proc_root: &Path, cgroup_root: &Path) -> MemoryObservations {
    let proc_available_bytes = read(&proc_root.join("meminfo"))
        .ok()
        .and_then(|text| mem_available(&text));
    let visible_cgroup =
        cgroup_memory(proc_root, cgroup_root).unwrap_or(VisibleCgroupMemory::Unknown);
    MemoryObservations {
        proc_available_bytes,
        visible_cgroup,
    }
}

fn read(path: &Path) -> io::Result<String> {
    const LIMIT: u64 = 256 * 1024;
    let mut text = String::new();
    File::open(path)?
        .take(LIMIT + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Linux observation exceeds its read limit",
        ));
    }
    Ok(text)
}

fn mem_available(text: &str) -> Option<u64> {
    let rest = text
        .lines()
        .find_map(|line| line.strip_prefix("MemAvailable:"))?;
    let mut fields = rest.split_whitespace();
    let kib = fields.next()?.parse::<u64>().ok()?;
    (fields.next() == Some("kB") && fields.next().is_none()).then_some(())?;
    kib.checked_mul(1024)
}

fn cgroup_memory(proc_root: &Path, cgroup_root: &Path) -> Option<VisibleCgroupMemory> {
    let mounts = read(&proc_root.join("self/mountinfo")).ok()?;
    let mounted = mounts
        .lines()
        .filter_map(|line| line.split_once(" - "))
        .any(|(left, right)| {
            let mut fields = left.split_whitespace().skip(3);
            fields.next() == Some("/")
                && fields.next() == Some("/sys/fs/cgroup")
                && right.split_whitespace().next() == Some("cgroup2")
        });
    if !mounted {
        return None;
    }
    let membership = read(&proc_root.join("self/cgroup")).ok()?;
    let group = membership
        .lines()
        .find_map(|line| line.strip_prefix("0::/"))?;
    if group.split('/').any(|part| matches!(part, "." | "..")) || group.starts_with('/') {
        return None;
    }

    let mut headroom: Option<u64> = None;
    let mut observed = false;
    for directory in cgroup_root
        .join(group)
        .ancestors()
        .take_while(|path| path.starts_with(cgroup_root))
    {
        let limit = match read(&directory.join("memory.max")) {
            Ok(limit) => limit,
            Err(error) if directory == cgroup_root && error.kind() == io::ErrorKind::NotFound => {
                continue;
            }
            Err(_) => return None,
        };
        observed = true;
        if limit.trim() == "max" {
            continue;
        }
        let limit = limit.trim().parse::<u64>().ok()?;
        let usage = read(&directory.join("memory.current"))
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()?;
        let remaining = limit.saturating_sub(usage);
        headroom = Some(headroom.map_or(remaining, |previous| previous.min(remaining)));
    }
    if !observed {
        return None;
    }
    Some(match headroom {
        Some(headroom_bytes) => VisibleCgroupMemory::Limited { headroom_bytes },
        None => VisibleCgroupMemory::NoVisibleLimit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        fs::create_dir_all(path.join("proc/self")).unwrap();
        fs::create_dir_all(path.join("cgroup/parent/leaf")).unwrap();
        fs::write(path.join("proc/self/cgroup"), "0::/parent/leaf\n").unwrap();
        fs::write(
            path.join("proc/self/mountinfo"),
            "1 0 0:1 / /sys/fs/cgroup rw - cgroup2 cgroup rw\n",
        )
        .unwrap();
        root
    }

    #[test]
    fn takes_minimum_headroom_across_visible_groups() {
        let root = fixture();
        let path = root.path();
        fs::write(
            path.join("proc/meminfo"),
            "MemTotal: 40 kB\nMemAvailable: 5 kB\n",
        )
        .unwrap();
        let group = path.join("cgroup");
        fs::write(group.join("parent/memory.max"), "1000\n").unwrap();
        fs::write(group.join("parent/memory.current"), "950\n").unwrap();
        fs::write(group.join("parent/leaf/memory.max"), "700\n").unwrap();
        fs::write(group.join("parent/leaf/memory.current"), "100\n").unwrap();
        let observations = observe(&path.join("proc"), &group);
        assert_eq!(observations.proc_available_bytes, Some(5120));
        assert_eq!(
            observations.visible_cgroup,
            VisibleCgroupMemory::Limited { headroom_bytes: 50 }
        );
        fs::write(group.join("parent/memory.current"), "1010\n").unwrap();
        assert_eq!(
            observe(&path.join("proc"), &group).visible_cgroup,
            VisibleCgroupMemory::Limited { headroom_bytes: 0 }
        );
    }

    #[test]
    fn distinguishes_no_visible_limit_from_missing_hierarchy() {
        let root = fixture();
        let path = root.path();
        let proc = path.join("proc");
        let group = path.join("cgroup");
        assert_eq!(
            observe(&proc, &group).visible_cgroup,
            VisibleCgroupMemory::Unknown
        );
        fs::write(group.join("parent/memory.max"), "max\n").unwrap();
        fs::write(group.join("parent/leaf/memory.max"), "max\n").unwrap();
        assert_eq!(
            observe(&proc, &group).visible_cgroup,
            VisibleCgroupMemory::NoVisibleLimit
        );
        fs::write(proc.join("self/cgroup"), "0::/parent/../leaf\n").unwrap();
        assert_eq!(
            observe(&proc, &group).visible_cgroup,
            VisibleCgroupMemory::Unknown
        );
        fs::write(
            proc.join("self/mountinfo"),
            "1 0 0:1 /nested /sys/fs/cgroup rw - cgroup2 cgroup rw\n",
        )
        .unwrap();
        assert_eq!(
            observe(&proc, &group).visible_cgroup,
            VisibleCgroupMemory::Unknown
        );
    }

    #[test]
    fn rejects_missing_bad_and_overflowing_proc_memory_values() {
        for text in [
            "MemFree: 5 kB",
            "MemAvailable:",
            "MemAvailable: 5 MB",
            "MemAvailable: 5 kB extra",
            "MemAvailable: 18446744073709551615 kB",
        ] {
            assert_eq!(mem_available(text), None);
        }
        let root = fixture();
        let path = root.path().join("proc/meminfo");
        fs::write(&path, vec![b' '; 256 * 1024 + 1]).unwrap();
        assert!(read(&path).is_err());
    }
}
