//! `install.sh` against a fake release on disk: it installs cigen and both providers after
//! checking the archive's SHA-256, and installs nothing when the check fails.

mod support;

use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::{TempDir, tempdir};

const BINARIES: &[&str] = &["cigen", "cigen-provider-github", "cigen-provider-circleci"];

/// The asset install.sh asks for on this machine.
fn asset() -> String {
    let arch = std::env::consts::ARCH;
    let os = match std::env::consts::OS {
        "linux" => "unknown-linux-musl",
        "macos" => "apple-darwin",
        other => panic!("install.sh has no build for {other}"),
    };
    format!("cigen-{arch}-{os}.tar.gz")
}

/// A release directory holding the asset and its `.sha256`. `binaries` go in the archive, each
/// a script that prints its name and version.
fn release(binaries: &[&str]) -> TempDir {
    let staging = tempdir().unwrap();
    for name in binaries {
        let path = staging.path().join(name);
        fs::write(&path, format!("#!/bin/sh\necho \"{name} 9.9.9\"\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let dir = tempdir().unwrap();
    let archive = dir.path().join(asset());
    let status = Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(staging.path())
        .args(binaries)
        .status()
        .unwrap();
    assert!(status.success());
    let digest = hex::encode(Sha256::digest(fs::read(&archive).unwrap()));
    fs::write(
        dir.path().join(format!("{}.sha256", asset())),
        format!("{digest}  {}\n", asset()),
    )
    .unwrap();
    dir
}

fn install(release: &Path, install_dir: &Path) -> Output {
    Command::new("sh")
        .arg(support::repo_root().join("install.sh"))
        .env(
            "CIGEN_DOWNLOAD_URL",
            format!("file://{}", release.display()),
        )
        .env("CIGEN_INSTALL_DIR", install_dir)
        .env("HOME", install_dir)
        .output()
        .unwrap()
}

#[test]
fn installs_cigen_and_both_providers_side_by_side() {
    let release = release(BINARIES);
    let target = tempdir().unwrap();
    let bin = target.path().join("bin");
    let output = install(release.path(), &bin);
    assert!(output.status.success(), "{output:?}");
    for name in BINARIES {
        let mode = fs::metadata(bin.join(name)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755, "{name}");
    }
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains(&format!("Installed cigen 9.9.9 to {}", bin.display())),
        "{stdout}"
    );
}

#[test]
fn a_checksum_mismatch_installs_nothing() {
    let release = release(BINARIES);
    let checksum = release.path().join(format!("{}.sha256", asset()));
    fs::write(&checksum, format!("{}  {}\n", "0".repeat(64), asset())).unwrap();
    let target = tempdir().unwrap();
    let bin = target.path().join("bin");
    let output = install(release.path(), &bin);
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("doesn't match its checksum"), "{stderr}");
    assert!(!bin.join("cigen").exists());
}

#[test]
fn a_missing_checksum_installs_nothing() {
    let release = release(BINARIES);
    fs::remove_file(release.path().join(format!("{}.sha256", asset()))).unwrap();
    let target = tempdir().unwrap();
    let output = install(release.path(), &target.path().join("bin"));
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("can't be verified"), "{stderr}");
}

#[test]
fn an_archive_without_the_providers_is_refused() {
    let release = release(&["cigen"]);
    let target = tempdir().unwrap();
    let output = install(release.path(), &target.path().join("bin"));
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("has no cigen-provider-github"), "{stderr}");
    assert!(!target.path().join("bin/cigen").exists());
}
