//! A cigen release on disk, laid out like the GitHub releases (`v<version>/cigen-<target>.tar.gz`
//! and its `.sha256`), holding the cigen binary under test. Generated workflows install the
//! release that generated them; mockci points them here with `CIGEN_RELEASE_URL`.
//!
//! The release folder is named after the binary's SHA-256, so every test process that tests one
//! build shares one folder instead of leaving its own behind (each is a 30 MB archive). It's built
//! in a staging folder beside it and renamed into place, so a folder this module made is complete.
//! One that something else emptied (CI's `Swatinem/rust-cache` restores `target/` with files taken
//! out of it) is rebuilt and replaced. Folders older than a day, from earlier builds or crashed
//! runs, are pruned.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Every folder this module makes starts with this, so pruning finds them all.
const PREFIX: &str = "cigen-release-";

/// A folder this old isn't in use: the one in use is touched each time a process picks it.
const STALE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// The release target the install step picks on this machine.
pub fn target() -> String {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        other => panic!("no cigen release target for {other}"),
    };
    let os = match std::env::consts::OS {
        "linux" => "unknown-linux-musl",
        "macos" => "apple-darwin",
        "windows" => "pc-windows-msvc",
        other => panic!("no cigen release target for {other}"),
    };
    format!("{arch}-{os}")
}

/// A release whose checksum matches.
pub fn release_url() -> String {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    file_url(DIR.get_or_init(|| release_dir("release", false)))
}

/// A release whose `.sha256` doesn't match its archive, as if the download were corrupt.
pub fn tampered_release_url() -> String {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    file_url(DIR.get_or_init(|| release_dir("tampered", true)))
}

/// A `file://` URL for `dir`; on Windows `file:///D:/...`, as Git Bash's curl takes it.
fn file_url(dir: &Path) -> String {
    let path = dir.display().to_string().replace('\\', "/");
    if path.starts_with('/') {
        format!("file://{path}")
    } else {
        format!("file:///{path}")
    }
}

/// Where release folders go: cargo's scratch directory for integration tests.
pub fn parent_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
}

/// The release folder for the binary under test, built if no process has built it yet.
pub fn release_dir(name: &str, tamper: bool) -> PathBuf {
    let parent = parent_dir();
    std::fs::create_dir_all(&parent).unwrap();
    let mut hasher = Sha256::new();
    hasher.update(std::fs::read(env!("CARGO_BIN_EXE_cigen")).unwrap());
    for file in archived_plugins() {
        hasher.update(std::fs::read(super::plugin_dir().join(file)).unwrap());
    }
    let digest = format!("{:x}", hasher.finalize());
    let dir = parent.join(format!("{PREFIX}{}-{name}", &digest[..16]));
    if !complete(&dir) {
        build_into(&dir, name, tamper);
    }
    touch(&dir);
    prune(&parent, &dir);
    dir
}

/// The executables the tests built that ship in the archive beside cigen, as in a real release:
/// the `.star` evaluator and the providers, which `cigen generate` in a setup job runs
/// (`setup_options.self_check`).
fn archived_plugins() -> Vec<String> {
    [
        "cigen-starlark",
        "cigen-provider-github",
        "cigen-provider-circleci",
    ]
    .iter()
    .map(|name| format!("{name}{}", std::env::consts::EXE_SUFFIX))
    .collect()
}

/// Whether `dir` holds the release's archive and its `.sha256`, both non-empty.
pub fn complete(dir: &Path) -> bool {
    let asset = format!("cigen-{}.tar.gz", target());
    let release = dir.join(format!("v{VERSION}"));
    [
        release.join(&asset),
        release.join(format!("{asset}.sha256")),
    ]
    .iter()
    .all(|file| std::fs::metadata(file).is_ok_and(|meta| meta.is_file() && meta.len() > 0))
}

/// A name beside `dir` no other process uses, for `kind` (`staging`, `incomplete`).
fn scratch(dir: &Path, kind: &str, name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    dir.with_file_name(format!(
        "{PREFIX}{kind}-{name}-{}-{nanos}",
        std::process::id()
    ))
}

/// Builds the release in a staging folder beside `dir`, then renames it into place. An
/// incomplete folder there is moved aside first (a rename, so no process sees it half deleted).
/// If another process got there first with a complete one, its folder is used and this one
/// deleted.
fn build_into(dir: &Path, name: &str, tamper: bool) {
    let staging = scratch(dir, "staging", name);
    let binary_dir = staging.join("bin");
    let release = staging.join(format!("v{VERSION}"));
    std::fs::create_dir_all(&binary_dir).unwrap();
    std::fs::create_dir_all(&release).unwrap();
    let binary = format!("cigen{}", std::env::consts::EXE_SUFFIX);
    std::fs::copy(env!("CARGO_BIN_EXE_cigen"), binary_dir.join(&binary)).unwrap();
    let plugins = archived_plugins();
    for file in &plugins {
        std::fs::copy(super::plugin_dir().join(file), binary_dir.join(file)).unwrap();
    }

    let asset = format!("cigen-{}.tar.gz", target());
    let archive = release.join(&asset);
    let status = Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(&binary_dir)
        .arg(&binary)
        .args(&plugins)
        .status()
        .unwrap();
    assert!(status.success(), "tar failed");
    std::fs::remove_dir_all(&binary_dir).unwrap();

    let mut digest = format!("{:x}", Sha256::digest(std::fs::read(&archive).unwrap()));
    if tamper {
        digest = digest.chars().rev().collect();
    }
    std::fs::write(
        release.join(format!("{asset}.sha256")),
        format!("{digest}  {asset}\n"),
    )
    .unwrap();

    // Another process may have replaced it while this one built.
    if dir.exists() && !complete(dir) {
        let aside = scratch(dir, "incomplete", name);
        // Another process may be moving it aside too; whichever wins, it's out of the way.
        if std::fs::rename(dir, &aside).is_ok() {
            let _ = std::fs::remove_dir_all(&aside);
        }
    }
    // Renaming onto a folder that exists and isn't empty fails, so the first one wins.
    if let Err(error) = std::fs::rename(&staging, dir) {
        std::fs::remove_dir_all(&staging).unwrap();
        assert!(
            complete(dir),
            "couldn't move the release into place: {error}"
        );
    }
}

/// Marks `dir` as in use, so pruning leaves it alone.
fn touch(dir: &Path) {
    if let Ok(file) = std::fs::File::open(dir) {
        let _ = file.set_modified(SystemTime::now());
    }
}

/// Deletes release and staging folders beside `keep` that nobody has used for a day.
fn prune(parent: &Path, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let ours = entry.file_name().to_string_lossy().starts_with(PREFIX);
        if !ours || path == keep {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > STALE_AFTER);
        if stale {
            // Another process may be pruning it too.
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}
