//! The release folder the end-to-end tests install cigen from: one per build of cigen, shared by
//! every test process, never one per process (each is a 30 MB archive).

use crate::support;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};
use support::release::{VERSION, parent_dir, release_dir, target};

const CHILD_ENV: &str = "CIGEN_RELEASE_FIXTURE_CHILD";

/// Run in a child process by `two_processes_share_one_folder`: writes the folder it picks to the
/// file `CIGEN_RELEASE_FIXTURE_CHILD` names. A file, because the parallel tests' output
/// capture can swallow a child's stdout.
#[test]
fn child_writes_its_release_dir() {
    if let Some(out) = std::env::var_os(CHILD_ENV) {
        let dir = release_dir("release", false);
        std::fs::write(out, dir.to_string_lossy().as_bytes()).unwrap();
    }
}

/// This process's staging folders for the `release` fixture. Other tests in the process stage
/// releases of their own names meanwhile, so only this name counts.
fn staging_folders_of_this_process() -> Vec<PathBuf> {
    let marker = format!("-release-{}-", std::process::id());
    std::fs::read_dir(parent_dir())
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            name.starts_with("cigen-release-staging-") && name.contains(&marker)
        })
        .collect()
}

#[test]
fn calls_in_one_process_share_one_folder() {
    let first = release_dir("release", false);
    assert_eq!(release_dir("release", false), first);
    let racing: Vec<PathBuf> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| release_dir("release", false)))
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert!(racing.iter().all(|dir| dir == &first), "{racing:?}");

    let asset = first.join(format!("v{VERSION}/cigen-{}.tar.gz", target()));
    assert!(asset.is_file(), "{}", asset.display());
    assert!(asset.with_extension("gz.sha256").is_file());
    assert!(
        !first.join("bin").exists(),
        "the staged binary is deleted once the archive is written"
    );
    assert!(
        staging_folders_of_this_process().is_empty(),
        "{:?}",
        staging_folders_of_this_process()
    );
    // The tampered release is a second folder, and only one.
    let tampered = release_dir("tampered", true);
    assert_ne!(tampered, first);
    assert_eq!(release_dir("tampered", true), tampered);
}

/// `name`'s full test name in this binary: its module path without the crate's name.
fn test_name(name: &str) -> String {
    match module_path!().split_once("::") {
        Some((_, module)) => format!("{module}::{name}"),
        None => name.to_string(),
    }
}

#[test]
fn two_processes_share_one_folder() {
    let expected = release_dir("release", false);
    let exe = std::env::current_exe().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    for child in 0..2 {
        let out = scratch.path().join(format!("child-{child}"));
        let output = Command::new(&exe)
            .args(["--exact", &test_name("child_writes_its_release_dir")])
            .env(CHILD_ENV, &out)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let dir = std::fs::read_to_string(&out).unwrap();
        assert_eq!(Path::new(&dir), expected);
    }
}

#[test]
fn folders_unused_for_a_day_are_pruned() {
    let parent = parent_dir();
    std::fs::create_dir_all(&parent).unwrap();
    let id = std::process::id();
    let old = parent.join(format!("cigen-release-{id}-old-test"));
    let fresh = parent.join(format!("cigen-release-{id}-fresh-test"));
    for dir in [&old, &fresh] {
        std::fs::create_dir_all(dir.join("v0")).unwrap();
    }
    let two_days_ago = SystemTime::now() - Duration::from_secs(2 * 24 * 60 * 60);
    std::fs::File::open(&old)
        .unwrap()
        .set_modified(two_days_ago)
        .unwrap();

    release_dir("release", false);
    assert!(!old.exists(), "a folder unused for two days is pruned");
    assert!(fresh.exists(), "a folder in use is kept");
    std::fs::remove_dir_all(&fresh).unwrap();
}
