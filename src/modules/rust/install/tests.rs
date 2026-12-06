//! The install step, run in `sh` with a fake `rustup`.

use super::super::{Rust, Toolchain};
use std::path::Path;
use std::process::Command;

/// A `rustup` whose active toolchain is `$FAKE_ACTIVE` and whose install and uninstall fail.
const BROKEN_RUSTUP: &str = r#"#!/bin/sh
case "$1 $2" in
  "show active-toolchain") echo "$FAKE_ACTIVE (default)" ;;
  *) exit 1 ;;
esac
"#;

fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn script() -> String {
    Rust {
        path: ".".to_string(),
        toolchain: Toolchain::File("rust-toolchain.toml".to_string()),
        components: Vec::new(),
        targets: Vec::new(),
        cache: false,
        lockfile: "Cargo.lock".to_string(),
    }
    .install_command()
}

/// Runs the step with rustup reporting `active`, and says whether every file in rustup's home
/// survived.
fn home_survives(active: &str) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("rustup"), BROKEN_RUSTUP).unwrap();
    make_executable(&bin.join("rustup"));
    let home = dir.path().join("rustup");
    let kept = [home.join("settings.toml"), home.join("toolchains/other/x")];
    for file in &kept {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "").unwrap();
    }
    let output = Command::new("sh")
        .arg("-c")
        .arg(script())
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("RUSTUP_HOME", &home)
        .env("FAKE_ACTIVE", active)
        .output()
        .unwrap();
    assert!(!output.status.success(), "the step must fail");
    kept.iter().all(|file| Path::new(file).exists())
}

#[test]
fn a_failed_uninstall_never_removes_more_than_the_toolchain() {
    for active in [
        "..",
        ".",
        "../toolchains",
        "../settings.toml",
        "a/../../toolchains",
        ".hidden",
    ] {
        assert!(home_survives(active), "{active}");
    }
}

#[test]
fn a_failed_uninstall_removes_the_toolchains_own_directory() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("rustup"), BROKEN_RUSTUP).unwrap();
    make_executable(&bin.join("rustup"));
    let home = dir.path().join("rustup");
    let own = home.join("toolchains/stable-x86_64-unknown-linux-gnu/bin/cargo");
    let other = home.join("toolchains/nightly-x86_64-unknown-linux-gnu/bin/cargo");
    for file in [&own, &other] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "").unwrap();
    }
    let status = Command::new("sh")
        .arg("-c")
        .arg(script())
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("RUSTUP_HOME", &home)
        .env("FAKE_ACTIVE", "stable-x86_64-unknown-linux-gnu")
        .status()
        .unwrap();
    assert!(!status.success());
    assert!(!own.exists(), "the broken toolchain is removed");
    assert!(other.exists(), "another toolchain is kept");
}
