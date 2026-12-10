//! `install.sh` against a fake release on disk: it installs cigen, both providers and the
//! `.star` evaluator after checking the archive's SHA-256, and installs nothing when the check
//! fails.

mod support;

use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::{TempDir, tempdir};

const BINARIES: &[&str] = &[
    "cigen",
    "cigen-provider-github",
    "cigen-provider-circleci",
    "cigen-starlark",
];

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
    release_of(&asset(), binaries)
}

fn release_of(asset: &str, binaries: &[&str]) -> TempDir {
    release_at(asset, "9.9.9", binaries)
}

/// [`release_of`], each binary printing `version`.
fn release_at(asset: &str, version: &str, binaries: &[&str]) -> TempDir {
    let staging = tempdir().unwrap();
    for name in binaries {
        let path = staging.path().join(name);
        cigen_mockci::write_executable(&path, &format!("#!/bin/sh\necho \"{name} {version}\"\n"))
            .unwrap();
    }
    let dir = tempdir().unwrap();
    let archive = dir.path().join(asset);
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
        dir.path().join(format!("{asset}.sha256")),
        format!("{digest}  {asset}\n"),
    )
    .unwrap();
    dir
}

fn install(release: &Path, install_dir: &Path) -> Output {
    install_command(release, install_dir).output().unwrap()
}

fn install_command(release: &Path, install_dir: &Path) -> Command {
    let mut command = Command::new("sh");
    command
        .arg(support::repo_root().join("install.sh"))
        .env(
            "CIGEN_DOWNLOAD_URL",
            format!("file://{}", release.display()),
        )
        .env("CIGEN_INSTALL_DIR", install_dir)
        .env("HOME", install_dir);
    command
}

/// Runs install.sh as Git Bash would on Windows: a stub `uname` first on PATH prints `system`
/// for `-s` and `x86_64` for `-m`, which is what Git Bash says on both Windows machines (on Arm
/// it runs emulated as x64).
fn install_on_windows(release: &Path, install_dir: &Path, system: &str) -> Output {
    install_with_stubs(release, install_dir, system, &[])
}

/// As `install_on_windows`, with more stub commands (name, script body) on PATH.
fn install_with_stubs(
    release: &Path,
    install_dir: &Path,
    system: &str,
    extra: &[(&str, &str)],
) -> Output {
    let stubs = tempdir().unwrap();
    for (name, body) in extra {
        let path = stubs.path().join(name);
        cigen_mockci::write_executable(&path, &format!("#!/bin/sh\n{body}\n")).unwrap();
    }
    let uname = stubs.path().join("uname");
    cigen_mockci::write_executable(
        &uname,
        &format!("#!/bin/sh\nif [ \"$1\" = -s ]; then echo {system}; else echo x86_64; fi\n"),
    )
    .unwrap();
    let path = format!(
        "{}:{}",
        stubs.path().display(),
        std::env::var("PATH").unwrap()
    );
    install_command(release, install_dir)
        .env("PATH", path)
        .output()
        .unwrap()
}

const WINDOWS_BINARIES: &[&str] = &[
    "cigen.exe",
    "cigen-provider-github.exe",
    "cigen-provider-circleci.exe",
    "cigen-starlark.exe",
];

#[test]
fn installs_the_exe_files_under_git_bash_on_windows() {
    let release = release_of("cigen-x86_64-pc-windows-msvc.tar.gz", WINDOWS_BINARIES);
    let target = tempdir().unwrap();
    let bin = target.path().join("bin");
    let output = install_on_windows(release.path(), &bin, "MINGW64_NT-10.0-26100");
    assert!(output.status.success(), "{output:?}");
    for name in WINDOWS_BINARIES {
        assert!(bin.join(name).is_file(), "{name}");
    }
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Installed cigen.exe 9.9.9"), "{stdout}");
}

#[test]
fn windows_on_arm_gets_the_arm_build_though_git_bash_says_x86_64() {
    let release = release_of("cigen-aarch64-pc-windows-msvc.tar.gz", WINDOWS_BINARIES);
    let target = tempdir().unwrap();
    let bin = target.path().join("bin");
    let output = install_on_windows(release.path(), &bin, "MINGW64_NT-10.0-26200-ARM64");
    assert!(output.status.success(), "{output:?}");
    assert!(bin.join("cigen.exe").is_file());
}

#[test]
fn msys2_and_cygwin_count_as_windows() {
    for (system, arch) in [
        ("MSYS_NT-10.0-26100", "x86_64"),
        // MSYS2's default shell, and its Clang shells.
        ("UCRT64_NT-10.0-26100", "x86_64"),
        ("CLANG64_NT-10.0-26100", "x86_64"),
        ("CLANGARM64_NT-10.0-26200", "aarch64"),
        ("CYGWIN_NT-10.0-26100", "x86_64"),
    ] {
        let release = release_of(
            &format!("cigen-{arch}-pc-windows-msvc.tar.gz"),
            WINDOWS_BINARIES,
        );
        let target = tempdir().unwrap();
        let bin = target.path().join("bin");
        let output = install_on_windows(release.path(), &bin, system);
        assert!(output.status.success(), "{system}: {output:?}");
        assert!(bin.join("cigen.exe").is_file(), "{system}");
    }
}

#[test]
fn installs_cigen_its_providers_and_its_evaluator_side_by_side() {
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

/// `install.sh 0.4.0` installs a release from before `cigen-starlark`.
#[test]
fn an_archive_without_the_evaluator_still_installs() {
    let release = release_at(&asset(), "0.4.0", &BINARIES[..3]);
    let target = tempdir().unwrap();
    let bin = target.path().join("bin");
    let output = install(release.path(), &bin);
    assert!(output.status.success(), "{output:?}");
    assert!(bin.join("cigen-provider-circleci").is_file());
    assert!(!bin.join("cigen-starlark").exists());
}

/// A later release without it is broken, and installs nothing.
#[test]
fn a_later_archive_without_the_evaluator_is_refused() {
    let release = release(&BINARIES[..3]);
    let target = tempdir().unwrap();
    let output = install(release.path(), &target.path().join("bin"));
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("has no cigen-starlark, which cigen 9.9.9 ships with"),
        "{stderr}"
    );
    assert!(!target.path().join("bin/cigen").exists());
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

#[test]
fn thirty_two_bit_windows_is_refused() {
    for system in ["MINGW32_NT-10.0-26100", "CLANG32_NT-10.0-26100"] {
        let release = release_of("cigen-x86_64-pc-windows-msvc.tar.gz", WINDOWS_BINARIES);
        let target = tempdir().unwrap();
        let bin = target.path().join("bin");
        let output = install_on_windows(release.path(), &bin, system);
        assert!(!output.status.success(), "{system}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("no build for 32-bit Windows"), "{stderr}");
        assert!(!bin.join("cigen.exe").exists(), "{system}");
    }
}

/// Git Bash's PATH holds `/d/a/x`, so the hint gives the install directory through `cygpath -u`.
#[test]
fn the_path_hint_on_windows_is_a_git_bash_path() {
    let release = release_of("cigen-x86_64-pc-windows-msvc.tar.gz", WINDOWS_BINARIES);
    let target = tempdir().unwrap();
    let bin = target.path().join("bin");
    let output = install_with_stubs(
        release.path(),
        &bin,
        "MINGW64_NT-10.0-26100",
        &[("cygpath", "echo /d/a/_temp/bin")],
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("/d/a/_temp/bin isn't on your PATH"),
        "{stdout}"
    );
}

/// A Windows TMPDIR has `\` in it: `sha256sum` puts a `\` before the hash of such a path, and
/// tar reads it as an escape, so install.sh reads the archive from stdin and extracts it from
/// inside its directory.
#[test]
fn a_backslash_in_tmpdir_still_installs() {
    let release = release(BINARIES);
    let target = tempdir().unwrap();
    let tmpdir = target.path().join(r"a\_temp");
    fs::create_dir_all(&tmpdir).unwrap();
    let bin = target.path().join("bin");
    let output = install_command(release.path(), &bin)
        .env("TMPDIR", &tmpdir)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(bin.join("cigen").is_file());
}
