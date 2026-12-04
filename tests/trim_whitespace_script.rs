//! `scripts/trim-trailing-whitespace.sh`, which the pre-commit hook runs on staged text files.
//! It runs under `sh`, which is dash on Linux CI and the system shell on macOS, so this covers
//! both.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn script() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/trim-trailing-whitespace.sh")
}

fn trim(dir: &Path, files: &[&str]) -> Output {
    Command::new("sh")
        .arg(script())
        .args(files)
        .current_dir(dir)
        .output()
        .expect("sh runs")
}

#[test]
fn trailing_blanks_go_and_a_final_newline_is_added() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("spaces.txt"), "one  \ntwo\t\nthree\n").unwrap();
    fs::write(dir.path().join("no_newline.txt"), "last line").unwrap();
    fs::write(dir.path().join("clean.txt"), "fine\n").unwrap();
    fs::write(dir.path().join("empty.txt"), "").unwrap();

    let output = trim(
        dir.path(),
        &["spaces.txt", "no_newline.txt", "clean.txt", "empty.txt"],
    );
    assert!(output.status.success(), "{output:?}");

    let read = |name: &str| fs::read_to_string(dir.path().join(name)).unwrap();
    assert_eq!(read("spaces.txt"), "one\ntwo\nthree\n");
    assert_eq!(read("no_newline.txt"), "last line\n");
    assert_eq!(read("clean.txt"), "fine\n");
    assert_eq!(read("empty.txt"), "");
    assert!(
        !dir.path().join("spaces.txt.bak").exists(),
        "sed's backup is removed"
    );
}

#[test]
fn missing_files_and_symlinks_are_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("target.txt"), "keep  \n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("target.txt", dir.path().join("link.txt")).unwrap();

    let output = trim(dir.path(), &["deleted.txt", "link.txt"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fs::read_to_string(dir.path().join("target.txt")).unwrap(),
        "keep  \n"
    );
    assert!(
        fs::symlink_metadata(dir.path().join("link.txt"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[test]
#[cfg(unix)]
fn a_file_it_cannot_change_fails_the_hook_and_says_which() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let locked = dir.path().join("locked");
    fs::create_dir(&locked).unwrap();
    fs::write(locked.join("file.txt"), "text  \n").unwrap();
    // A read-only directory: sed can't create its backup or replacement file there.
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();

    let output = trim(dir.path(), &["locked/file.txt"]);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    if nix_root() {
        // root can write anywhere, so there's no failure to check.
        return;
    }
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("locked/file.txt"), "{stderr}");
}

/// Whether the tests run as root (some CI containers do).
fn nix_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim() == "0")
        .unwrap_or(false)
}
