//! Issue #270: macOS keeps Playwright's browsers in `~/Library/Caches/ms-playwright`, not the
//! `~/.cache/ms-playwright` the module caches, and has no `/etc/os-release` for the key's OS
//! part. These run the generated version step under `sh` as a macOS or Linux runner, with
//! `uname`, `sw_vers` and pnpm stubbed.
use super::*;
use std::path::Path;
use std::process::Command;

/// The version step's script for `provider`.
fn version_step(provider: &str) -> String {
    let dir = project(PNPM_PROJECT);
    let steps = playwright("{}", &dir)
        .unwrap()
        .expand(provider)
        .unwrap()
        .before;
    command(find(&steps, "Find Playwright's version"))
}

/// Runs `script` in `cwd` as a runner whose `uname -s` is `os` and whose macOS version is
/// `macos`, with `home` as `$HOME`. Returns what it wrote to `$GITHUB_OUTPUT`.
fn run_as(script: &str, os: &str, macos: &str, home: &Path, cwd: &Path) -> String {
    let bin = tempfile::tempdir().unwrap();
    for (name, body) in [
        ("uname", format!("echo {os}")),
        ("sw_vers", format!("echo {macos}")),
        ("pnpm", "echo 'Version 1.49.0'".to_string()),
    ] {
        let path = bin.path().join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        Command::new("chmod").arg("+x").arg(&path).status().unwrap();
    }
    let output = cwd.join("github_output");
    fs::write(&output, "").unwrap();
    let run = Command::new("sh")
        .args(["-e", "-c", script])
        .current_dir(cwd)
        .env("HOME", home)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.path().display()))
        .env("GITHUB_OUTPUT", &output)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{script}\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    fs::read_to_string(output).unwrap()
}

/// The value of `name=` in a step's outputs.
fn output<'a>(outputs: &'a str, name: &str) -> &'a str {
    outputs
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{name}=")))
        .unwrap_or_else(|| panic!("no `{name}` in {outputs}"))
}

#[test]
fn on_macos_the_browsers_go_into_the_cached_directory() {
    for provider in ["github", "circleci"] {
        let script = version_step(provider);
        let home = tempfile::tempdir().unwrap();
        let cwd = tempfile::tempdir().unwrap();
        // Twice: a self-hosted runner keeps its home from run to run.
        for _ in 0..2 {
            run_as(&script, "Darwin", "15.1", home.path(), cwd.path());
        }
        let library = home.path().join("Library/Caches/ms-playwright");
        // What Playwright installs on macOS lands where the cache saves and restores.
        fs::write(library.join("chromium-1148"), "browser").unwrap();
        assert_eq!(
            fs::read_to_string(home.path().join(".cache/ms-playwright/chromium-1148")).unwrap(),
            "browser",
            "{provider}"
        );
    }
}

#[test]
fn browsers_a_mac_already_has_are_left_alone() {
    let script = version_step("github");
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let library = home.path().join("Library/Caches/ms-playwright");
    fs::create_dir_all(&library).unwrap();
    fs::write(library.join("webkit-2104"), "kept").unwrap();
    run_as(&script, "Darwin", "15.1", home.path(), cwd.path());
    assert!(!fs::symlink_metadata(&library).unwrap().is_symlink());
    let entries: Vec<_> = fs::read_dir(&library)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, ["webkit-2104"]);
    assert_eq!(
        fs::read_to_string(library.join("webkit-2104")).unwrap(),
        "kept"
    );
}

#[test]
fn on_linux_nothing_is_linked() {
    let script = version_step("github");
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    run_as(&script, "Linux", "", home.path(), cwd.path());
    assert!(!home.path().join("Library").exists());
}

#[test]
fn the_key_names_the_macos_version() {
    let script = version_step("github");
    let os = |version: &str| {
        let home = tempfile::tempdir().unwrap();
        let cwd = tempfile::tempdir().unwrap();
        let outputs = run_as(&script, "Darwin", version, home.path(), cwd.path());
        output(&outputs, "os").to_string()
    };
    // Playwright builds per macOS release, so 14 and 15 never share browsers; a patch release
    // keeps the cache.
    assert_ne!(os("14.7"), os("15.1"));
    assert_ne!(os("15.0"), os("15.1"));
    assert_eq!(os("15.1"), os("15.1.1"));
}

#[test]
fn on_linux_the_key_still_reads_the_os_release() {
    // Linux keys are what they were before macOS had a key of its own.
    let script = version_step("github");
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let outputs = run_as(&script, "Linux", "", home.path(), cwd.path());
    let before = Command::new("sh")
        .args([
            "-c",
            "cat /etc/os-release 2>/dev/null | cksum | cut -d ' ' -f 1",
        ])
        .output()
        .unwrap();
    assert_eq!(
        output(&outputs, "os"),
        String::from_utf8_lossy(&before.stdout).trim()
    );
}

#[test]
fn on_circleci_the_key_files_name_the_macos_version() {
    let script = version_step("circleci");
    let files = |version: &str| {
        let home = tempfile::tempdir().unwrap();
        let cwd = tempfile::tempdir().unwrap();
        run_as(&script, "Darwin", version, home.path(), cwd.path());
        let dir = cwd.path().join("node_modules/.cache/cigen-playwright");
        (
            fs::read_to_string(dir.join("playwright_version-os")).unwrap(),
            fs::read_to_string(dir.join("playwright_version-browsers")).unwrap(),
        )
    };
    let (os14, browsers14) = files("14.7");
    let (os15, browsers15) = files("15.1");
    assert_ne!(os14, os15);
    assert_ne!(browsers14, browsers15);
}
