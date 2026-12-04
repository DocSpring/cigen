//! A cigen release on disk, laid out like the GitHub releases (`v<version>/cigen-<target>.tar.gz`
//! and its `.sha256`), holding the cigen binary under test. Generated workflows install the
//! release that generated them; mockci points them here with `CIGEN_RELEASE_URL`.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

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
        other => panic!("no cigen release target for {other}"),
    };
    format!("{arch}-{os}")
}

/// A release whose checksum matches.
pub fn release_url() -> String {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    file_url(DIR.get_or_init(|| build("release", false)))
}

/// A release whose `.sha256` doesn't match its archive, as if the download were corrupt.
pub fn tampered_release_url() -> String {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    file_url(DIR.get_or_init(|| build("tampered", true)))
}

fn file_url(dir: &Path) -> String {
    format!("file://{}", dir.display())
}

fn build(name: &str, tamper: bool) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("cigen-release-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&root);
    let staging = root.join("staging");
    let release = root.join(format!("v{VERSION}"));
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::create_dir_all(&release).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_cigen"), staging.join("cigen")).unwrap();

    let asset = format!("cigen-{}.tar.gz", target());
    let archive = release.join(&asset);
    let status = Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(&staging)
        .arg("cigen")
        .status()
        .unwrap();
    assert!(status.success(), "tar failed");

    let mut digest = format!("{:x}", Sha256::digest(std::fs::read(&archive).unwrap()));
    if tamper {
        digest = digest.chars().rev().collect();
    }
    std::fs::write(
        release.join(format!("{asset}.sha256")),
        format!("{digest}  {asset}\n"),
    )
    .unwrap();
    root
}
