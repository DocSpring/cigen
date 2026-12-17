//! cigen's reading of `.dockerignore` against a real `docker build` (#894): each case builds a
//! context `FROM scratch` with `COPY . /`, exports the image's files, and compares them with the
//! files cigen says reach the build. Skips, saying so, where Docker can't build, unless
//! `CIGEN_REQUIRE_DOCKER` is set: CI's `docker_ignore` job runs them on a runner with Docker.

use super::parse;
use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Stdio};

const FILES: &[&str] = &[
    "README.md",
    "a.md",
    "docs/x.md",
    "docs/deep/y.md",
    "src/a.rs",
    "src/gen/b.rs",
    "file1.txt",
    "file12.txt",
    "file.txt",
    "a/b",
    "a/x/y/b",
    "x/a/b",
    "target/debug/z",
    "dir with space/f",
    "a/tmp/t",
];

/// Every form cigen reads.
const CASES: &[&str] = &[
    "docs\n",
    "src/gen\n",
    "/docs\n",
    "docs/\n",
    "./docs\n",
    "*.md\n",
    "*/*.md\n",
    "*\n",
    "file?.txt\n",
    "**/*.md\n",
    "a/**/b\n",
    "a/**\n",
    "**\n",
    "**/b\n",
    "target/*/z\n",
    "\u{feff}# comment\n\n  \ntarget\n",
    "dir with space\n",
    "  docs  \n",
    // `!` exceptions (#901): the last matching pattern decides, and a pattern matches the
    // directories holding a path too.
    "*\n!a\n",
    "*\n!a\na/tmp\n",
    "docs\n!docs/deep/y.md\n",
    "!docs/x.md\ndocs\n",
    "*.md\n!README.md\n",
    "*\n!a/x\n!src/gen/b.rs\n",
];

/// Whether Docker can build here. CI's `docker_ignore` job sets `CIGEN_REQUIRE_DOCKER`, so a
/// runner without Docker fails these tests rather than skipping them.
fn docker_builds() -> bool {
    let builds = Command::new("docker")
        .args(["buildx", "version"])
        .output()
        .is_ok_and(|output| output.status.success());
    assert!(
        builds || std::env::var_os("CIGEN_REQUIRE_DOCKER").is_none(),
        "CIGEN_REQUIRE_DOCKER is set, but Docker can't build here"
    );
    builds
}

/// The files a `docker build` of `context` copies in.
fn built(context: &Path, out: &Path, dockerfile: Option<&str>) -> BTreeSet<String> {
    let mut command = Command::new("docker");
    command
        .env("DOCKER_BUILDKIT", "1")
        .args(["build", "-q", "--output"])
        .arg(format!("type=local,dest={}", out.display()));
    match dockerfile {
        Some(file) => command.args(["-f", file]),
        None => command.args(["-f", "-"]),
    };
    let mut child = command
        .arg(context)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start docker");
    use std::io::Write;
    let mut stdin = child.stdin.take().unwrap();
    if dockerfile.is_none() {
        stdin.write_all(b"FROM scratch\nCOPY . /\n").unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    walkdir(out)
}

/// The files a `docker build` of `context` with no `-f` (its own `Dockerfile`) copies in.
fn built_default(context: &Path, out: &Path) -> BTreeSet<String> {
    let output = Command::new("docker")
        .env("DOCKER_BUILDKIT", "1")
        .args(["build", "-q", "--output"])
        .arg(format!("type=local,dest={}", out.display()))
        .arg(context)
        .output()
        .expect("run docker");
    assert!(output.status.success(), "{output:?}");
    walkdir(out)
}

fn walkdir(root: &Path) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                let rel = path.strip_prefix(root).unwrap();
                files.insert(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    files
}

#[test]
fn cigen_reads_each_pattern_as_docker_does() {
    if !docker_builds() {
        eprintln!("skipped: Docker can't build here");
        return;
    }
    for case in CASES {
        let dir = tempfile::tempdir().unwrap();
        let context = dir.path().join("context");
        for file in FILES {
            let path = context.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, file).unwrap();
        }
        std::fs::write(context.join(".dockerignore"), case).unwrap();
        let docker = built(&context, &dir.path().join("out"), None);
        let ignore = parse(case).unwrap_or_else(|why| panic!("{case:?}: {why}"));
        let cigen: BTreeSet<String> = FILES
            .iter()
            .chain(&[".dockerignore"])
            .filter(|file| !ignore.excludes(file))
            .map(|file| file.to_string())
            .collect();
        assert_eq!(cigen, docker, "{case:?}");
    }
}

/// Which ignore file BuildKit reads: `<Dockerfile>.dockerignore` beside the Dockerfile over the
/// context's own: for a Dockerfile named with `-f`, and for the context's own `Dockerfile` with
/// no `-f`.
#[test]
fn a_dockerfiles_own_ignore_file_wins_over_the_contexts() {
    if !docker_builds() {
        eprintln!("skipped: Docker can't build here");
        return;
    }
    for (dockerfile, own, named) in [
        (
            "context/Dockerfile",
            "context/Dockerfile.dockerignore",
            false,
        ),
        (
            "context/Dockerfile",
            "context/Dockerfile.dockerignore",
            true,
        ),
        (
            "build/App.Dockerfile",
            "build/App.Dockerfile.dockerignore",
            true,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let context = dir.path().join("context");
        for file in ["by-context.txt", "by-dockerfile.txt"] {
            std::fs::create_dir_all(&context).unwrap();
            std::fs::write(context.join(file), file).unwrap();
        }
        std::fs::write(
            context.join(".dockerignore"),
            "by-context.txt\nDockerfile*\n",
        )
        .unwrap();
        let dockerfile = dir.path().join(dockerfile);
        std::fs::create_dir_all(dockerfile.parent().unwrap()).unwrap();
        std::fs::write(&dockerfile, "FROM scratch\nCOPY . /\n").unwrap();
        std::fs::write(dir.path().join(own), "by-dockerfile.txt\nDockerfile*\n").unwrap();
        let out = dir.path().join("out");
        let files = if named {
            built(&context, &out, Some(dockerfile.to_str().unwrap()))
        } else {
            built_default(&context, &out)
        };
        assert!(
            files.contains("by-context.txt"),
            "{dockerfile:?}: {files:?}"
        );
        assert!(
            !files.contains("by-dockerfile.txt"),
            "{dockerfile:?}: {files:?}"
        );
    }
}
