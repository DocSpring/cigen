//! `scripts/on-dev clean --merged` removes the copies of worktrees that are done (clean, at a
//! commit origin/main holds) or gone, and keeps the main checkout's, an unmerged or dirty
//! worktree's, one a lease names and one whose worktree holds a run's lock. It runs against
//! `local` with a temporary HOME, and a fake `fleetlayer` whose lease list names one copy.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

/// `command` with none of the caller's environment but `PATH`, `HOME` and `TMPDIR`, as in
/// `tests/on_dev_kinds.rs`: the commit hook's `GIT_DIR` or an on-dev slot's variables would
/// change what git or on-dev does here.
fn isolated(command: &mut Command) -> &mut Command {
    command.env_clear();
    for name in ["PATH", "HOME", "TMPDIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = isolated(&mut Command::new("git"))
        .args(["-c", "user.email=a@b", "-c", "user.name=a"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[test]
fn clean_merged_removes_only_finished_and_gone_copies() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let repo = dir.path().join("main");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "trunk"]);
    fs::write(repo.join("a"), "a\n").unwrap();
    git(&repo, &["add", "a"]);
    git(&repo, &["commit", "-qm", "a"]);
    git(&repo, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let tree = |name: &str| {
        let path = dir.path().join(name);
        git(
            &repo,
            &["worktree", "add", "-q", "-b", name, path.to_str().unwrap()],
        );
        path
    };
    tree("merged");
    let open = tree("open");
    fs::write(open.join("b"), "b\n").unwrap();
    git(&open, &["add", "b"]);
    git(&open, &["commit", "-qm", "b"]);
    let dirty = tree("dirty");
    fs::write(dirty.join("a"), "changed\n").unwrap();
    tree("leased");
    let locked = tree("locked");
    let locks =
        Path::new(&git(&locked, &["rev-parse", "--absolute-git-dir"])).join("on-dev-locks/local");
    fs::create_dir_all(&locks).unwrap();
    fs::write(locks.join("pid"), std::process::id().to_string()).unwrap();

    let machine = String::from_utf8(
        Command::new("sh")
            .args(["-c", "hostname -s 2> /dev/null || hostname"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_string();
    let checkouts = home.join(".cache/cigen-on-dev/checkouts");
    let names = [
        "main", "merged", "open", "dirty", "leased", "locked", "gone",
    ];
    for name in names {
        fs::create_dir_all(checkouts.join(format!("{machine}-{name}/target"))).unwrap();
    }
    // Another machine's copy is never this machine's to remove.
    fs::create_dir_all(checkouts.join("elsewhere-gone")).unwrap();

    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let fake = bin.join("fleetlayer");
    fs::write(
        &fake,
        format!("#!/bin/sh\necho \"held #1 x: cigen on-dev: 'true' ({machine}-leased)\"\n"),
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/on-dev");
    let output = isolated(&mut Command::new("sh"))
        .arg(script)
        .args(["clean", "--merged"])
        .current_dir(&repo)
        .env("HOME", &home)
        .env(
            "PATH",
            format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()),
        )
        .env("CIGEN_DEV_HOST", "local local-kind")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");

    let mut left: Vec<String> = fs::read_dir(&checkouts)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    let mut expected: Vec<String> = ["main", "open", "dirty", "leased", "locked"]
        .iter()
        .map(|name| format!("{machine}-{name}"))
        .chain(["elsewhere-gone".to_string()])
        .collect();
    expected.sort();
    assert_eq!(left, expected, "{output:?}");
}
