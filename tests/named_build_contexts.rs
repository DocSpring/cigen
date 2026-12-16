//! A named build context that is a project folder (#835): `--build-context lib=lib` hashes the
//! folder's files, and only the paths the Dockerfile copies from it when every use of the name is
//! a `COPY --from=lib` of literal paths. Anything cigen can't place hashes the whole folder.

mod support;

use std::path::Path;
use support::container_mounts::{repo_for, write};

const BUILD: &str =
    "docker build --build-context lib=lib -t worker:latest -f worker/Dockerfile worker";

/// `cigen hash --job test`, after staging every change.
fn hash(root: &Path) -> String {
    let status = cigen::git::command(root)
        .args(["add", "-A"])
        .status()
        .unwrap();
    assert!(status.success());
    let output = support::cigen()
        .current_dir(root)
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// A repository whose job runs `command`, with `worker/Dockerfile` reading `dockerfile` and a
/// `lib` folder of crates and fixtures.
fn repo(command: &str, dockerfile: &str) -> tempfile::TempDir {
    let dir = repo_for(command, "github");
    let root = dir.path();
    write(root, "worker/Dockerfile", dockerfile);
    write(root, "lib/Cargo.toml", "[workspace]\n");
    write(root, "lib/crates/a/src/lib.rs", "pub fn a() {}\n");
    write(root, "lib/fixtures/big.json", "{}\n");
    dir
}

/// Whether changing `path` in a job running `command` with `dockerfile` changes its hash.
fn reruns(command: &str, dockerfile: &str, path: &str) -> bool {
    let dir = repo(command, dockerfile);
    let before = hash(dir.path());
    assert_eq!(
        before,
        hash(dir.path()),
        "the job is hashable: {command}\n{dockerfile}"
    );
    write(dir.path(), path, "changed\n");
    before != hash(dir.path())
}

const COPIES: &str = "FROM rust:1\nCOPY --from=lib Cargo.toml /lib/Cargo.toml\n\
                      COPY --from=lib --chown=1:1 crates/ /lib/crates/\nRUN cargo build\n";

#[test]
fn only_the_paths_copied_from_a_named_context_count() {
    assert!(!reruns(BUILD, COPIES, "lib/fixtures/big.json"));
    assert!(reruns(BUILD, COPIES, "lib/crates/a/src/lib.rs"));
    assert!(reruns(BUILD, COPIES, "lib/Cargo.toml"));
    assert!(reruns(BUILD, COPIES, "lib/.dockerignore"));
    // The action's `build-contexts` too.
    let action = "docker buildx build --build-context=lib=./lib -f worker/Dockerfile worker";
    assert!(!reruns(action, COPIES, "lib/fixtures/big.json"));
    assert!(reruns(action, COPIES, "lib/crates/a/src/lib.rs"));
}

/// Each use of the name cigen can't place hashes the whole folder.
#[test]
fn a_use_cigen_cannot_place_hashes_the_whole_context() {
    let copy = "COPY --from=lib Cargo.toml /lib/Cargo.toml\n";
    for dockerfile in [
        format!("FROM rust:1\n{copy}RUN --mount=from=lib,target=/l make\n"),
        format!("FROM lib AS src\nFROM rust:1\n{copy}COPY --from=src fixtures /f\n"),
        format!("FROM rust:1\nARG SRC=lib\n{copy}"),
        format!("FROM rust:1\n{copy}COPY --from=lib --parents crates/ /c/\n"),
        format!("FROM rust:1\n{copy}COPY --from=lib --exclude=x crates/ /c/\n"),
        format!("FROM rust:1\n{copy}COPY --from=lib crates/*/src /c/\n"),
        format!("FROM rust:1\n{copy}COPY --from=lib $DIR /c/\n"),
        format!("FROM rust:1\n{copy}COPY --from=lib . /c/\n"),
        format!("FROM rust:1\n{copy}COPY --from=lib ../lib /c/\n"),
        format!("FROM rust:1\n{copy}COPY --from=lib <<EOF /c\nx\nEOF\n"),
        format!("# syntax=example/frontend:1\nFROM rust:1\n{copy}"),
        format!("FROM rust:1\n{copy}# lib's fixtures are big\n"),
        "FROM rust:1\nRUN make\n".to_string(),
    ] {
        assert!(
            reruns(BUILD, &dockerfile, "lib/fixtures/big.json"),
            "{dockerfile}"
        );
    }
    // A build argument that names it.
    let command = format!("{BUILD} --build-arg SRC=lib");
    assert!(reruns(&command, COPIES, "lib/fixtures/big.json"));
}

/// A copied path that is a link, or holds one, hashes the whole folder: BuildKit's copy of a
/// link isn't something cigen models.
#[cfg(unix)]
#[test]
fn a_link_in_a_copied_path_hashes_the_whole_context() {
    let dir = repo(BUILD, COPIES);
    let root = dir.path();
    std::os::unix::fs::symlink("../../fixtures", root.join("lib/crates/a/data")).unwrap();
    let before = hash(root);
    write(root, "lib/fixtures/big.json", "changed\n");
    assert_ne!(before, hash(root));
}

/// A copied path under a link (`lib/crates` itself is one) hashes the whole folder too.
#[cfg(unix)]
#[test]
fn a_link_above_a_copied_path_hashes_the_whole_context() {
    let dockerfile = "FROM rust:1\nCOPY --from=lib crates/a/ /lib/crates/a/\n";
    let dir = repo(BUILD, dockerfile);
    let root = dir.path();
    std::fs::rename(root.join("lib/crates"), root.join("lib/real")).unwrap();
    std::os::unix::fs::symlink("real", root.join("lib/crates")).unwrap();
    let before = hash(root);
    assert_eq!(before, hash(root), "the job is hashable");
    write(root, "lib/fixtures/big.json", "changed\n");
    assert_ne!(before, hash(root));
}

/// The main context isn't narrowed: every file under it counts.
#[test]
fn the_main_context_is_not_narrowed() {
    let dockerfile = "FROM rust:1\nCOPY Cargo.toml /\n";
    assert!(reruns(
        "docker build -f worker/Dockerfile lib",
        dockerfile,
        "lib/fixtures/big.json"
    ));
}

/// A named context that isn't a folder in the project makes the job always run.
#[test]
fn a_named_context_outside_the_project_is_unhashable() {
    for command in [
        "docker build --build-context lib=missing -f worker/Dockerfile worker",
        "docker build --build-context lib=../elsewhere -f worker/Dockerfile worker",
    ] {
        let dir = repo(command, COPIES);
        assert_ne!(hash(dir.path()), hash(dir.path()), "{command}");
    }
}
