//! A local action hashes only when it's YAML and POSIX shell (and a `Dockerfile`), from the last
//! review of #169: any other file may find its own place in ways no list of tokens covers
//! (Python's `__file__`, Node's `module.filename`, PowerShell's `$PSScriptRoot`), and a file
//! cigen can't read as UTF-8 can't be checked at all. Each probe here makes the job unhashable;
//! a shell-only action still hashes, and a change to its script still reruns the job.

use crate::support;

use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: [\"src/**\"]\n        steps:\n          - uses: ./.github/actions/check\n";

const ACTION: &str = ".github/actions/check";

/// `cigen hash --job test` in `repo`.
fn hash_in(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// A repository whose action runs `run` (a composite step) or is a `node20` action (`run` is
/// `None`), with `files` (path in the action, bytes) beside its metadata.
fn repo(run: Option<&str>, files: &[(&str, &[u8])]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    let metadata = match run {
        Some(run) => {
            format!("runs:\n  using: composite\n  steps:\n    - run: {run}\n      shell: bash\n")
        }
        None => "runs:\n  using: node20\n  main: main.js\n".to_string(),
    };
    repo.write("cigen.yml", CONFIG)
        .write("src/lib.rs", "pub fn one() {}\n")
        .write(&format!("{ACTION}/action.yml"), &metadata)
        .write(".github/actions/shared/cfg.json", "{}\n")
        .write(".github/actions/node_modules/cfgmod/index.js", "1\n");
    for (path, bytes) in files {
        let path = repo.path().join(ACTION).join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    repo.commit("initial");
    repo
}

fn unhashable(repo: &FixtureRepo, what: &str) {
    assert_ne!(
        hash_in(repo),
        hash_in(repo),
        "{what} must make the job unhashable"
    );
}

#[test]
fn a_file_in_another_language_makes_the_action_unhashable() {
    let python = b"from pathlib import Path\nprint((Path(__file__).resolve().parent.parent / 'shared' / 'cfg.json').read_text())\n";
    let argv =
        b"import os, sys\nroot = os.path.dirname(os.path.dirname(os.path.abspath(sys.argv[0])))\n";
    let pardir = b"import os, sys\nos.chdir(sys.path[0]); os.chdir(os.pardir)\nprint(open('shared/cfg.json').read())\n";
    let node =
        b"const p = require('path');\nconst d = p.parse(p.parse(process.argv[1]).dir).dir;\n";
    let ruby =
        b"require 'pathname'\nputs Pathname.new(__dir__).parent.join('shared/cfg.json').read\n";
    let pwsh = b"Get-Content (Join-Path (Split-Path -Parent $PSScriptRoot) 'shared/cfg.json')\n";
    for (run, file, bytes) in [
        (
            "python3 $GITHUB_ACTION_PATH/main.py",
            "main.py",
            &python[..],
        ),
        ("python3 $GITHUB_ACTION_PATH/main.py", "main.py", argv),
        ("python3 $GITHUB_ACTION_PATH/main.py", "main.py", pardir),
        ("node $GITHUB_ACTION_PATH/main.js", "main.js", node),
        ("ruby $GITHUB_ACTION_PATH/main.rb", "main.rb", ruby),
        ("pwsh $GITHUB_ACTION_PATH/main.ps1", "main.ps1", pwsh),
    ] {
        unhashable(&repo(Some(run), &[(file, bytes)]), file);
    }
}

#[test]
fn a_node_action_that_finds_its_own_place_is_unhashable() {
    for main in [
        &b"const d = require('path').dirname(module.filename);\n"[..],
        b"console.log(require.main.filename);\n",
        // A bare require resolves up through a parent node_modules.
        b"console.log(require('cfgmod'));\n",
    ] {
        unhashable(&repo(None, &[("main.js", main)]), "a node20 action");
    }
}

/// A shell script cigen can't read as UTF-8, or a file it can't read at all, can't be checked.
#[test]
fn a_file_that_isnt_utf8_makes_the_action_unhashable() {
    let mut utf16 = vec![0xff, 0xfe];
    for unit in "Get-Content \"$PSScriptRoot/../shared/cfg.json\"\r\n".encode_utf16() {
        utf16.extend(unit.to_le_bytes());
    }
    let latin1 = b"#!/bin/sh\n# calf\xe9\necho hi\n";
    let binary = b"\x7fELF\x02\x01\x01\x00\x00\x00";
    for (run, file, bytes) in [
        ("pwsh $GITHUB_ACTION_PATH/main.ps1", "main.ps1", &utf16[..]),
        ("sh $GITHUB_ACTION_PATH/run.sh", "run.sh", latin1),
        ("$GITHUB_ACTION_PATH/tool", "tool", binary),
    ] {
        unhashable(&repo(Some(run), &[(file, bytes)]), file);
    }
}

/// The shell's own place in its other spellings.
#[test]
fn a_shell_script_that_finds_its_own_place_is_unhashable() {
    for script in [
        &b"cat \"$(cd \"${0%/*}\" && pwd)/../shared/cfg.json\"\n"[..],
        b"here=${0:-.}\ncat \"$here\"/x\n",
        b"#!/bin/bash\ncat \"$BASH_ARGV0\"\n",
    ] {
        unhashable(
            &repo(
                Some("bash $GITHUB_ACTION_PATH/run.sh"),
                &[("run.sh", script)],
            ),
            &String::from_utf8_lossy(script),
        );
    }
}

/// `$GITHUB_ACTION_PATH//etc/hostname` is the host's file, not the action's.
#[test]
fn an_absolute_literal_after_the_action_path_is_unhashable() {
    unhashable(
        &repo(Some("cat $GITHUB_ACTION_PATH//etc/hostname"), &[]),
        "a literal starting with `/`",
    );
}

/// A shell-only action hashes, with an extensionless script known by its shebang, and an edit
/// to its script reruns the job.
#[test]
fn a_shell_only_action_hashes_and_follows_its_script() {
    let repo = repo(
        Some("sh $GITHUB_ACTION_PATH/run.sh && $GITHUB_ACTION_PATH/tool"),
        &[
            ("run.sh", b"echo hi\n"),
            ("tool", b"#!/usr/bin/env bash\necho tool\n"),
        ],
    );
    let first = hash_in(&repo);
    assert_eq!(first, hash_in(&repo));
    repo.write(
        &format!("{ACTION}/tool"),
        "#!/usr/bin/env bash\necho changed\n",
    );
    repo.commit("edit");
    assert_ne!(first, hash_in(&repo));
}
