//! `scripts/on-dev` takes the `cigen-workspace-test` lease before the build slot for a run of
//! the whole workspace's tests, so at most two run at once across the fleet and nobody holds a
//! build slot while waiting; a run of one package or test doesn't, and without that kind a whole
//! run goes straight on with a note. A fake `fleetlayer` on `PATH` logs each call, and runs the
//! command it's given under `cigen-workspace-test`.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

/// `command` with none of the caller's environment but `PATH`, `HOME` and `TMPDIR`, as in
/// `tests/it/on_dev_kinds.rs`.
fn isolated(command: &mut Command) -> &mut Command {
    command.env_clear();
    for name in ["PATH", "HOME", "TMPDIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
}

/// The `fleetlayer` calls `scripts/on-dev <args>` makes, each as `lease list` or `lease run <kind>`,
/// with the kind `cigen-workspace-test` known or not, and what it says on stderr.
fn calls(args: &[&str], kind_known: bool) -> (Vec<String>, String) {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let known = if kind_known {
        "echo 'cigen-workspace-test: 0 of 2 slots held'"
    } else {
        "true"
    };
    let fake = dir.path().join("fleetlayer");
    fs::write(
        &fake,
        format!(
            "#!/bin/sh\necho \"$1 $2 $3\" >> '{log}'\n\
             case \"$2 $3\" in\n\
             'list '*) echo 'local-kind: 0 of 1 slots held'; {known} ;;\n\
             'run cigen-workspace-test') while [ \"$1\" != -- ]; do shift; done; shift; exec \"$@\" ;;\n\
             esac\n",
            log = log.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    let checkout = dir.path().join("checkout");
    fs::create_dir(&checkout).unwrap();
    let init = isolated(&mut Command::new("git"))
        .args(["init", "-q"])
        .current_dir(&checkout)
        .status();
    assert!(init.unwrap().success());
    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").unwrap()
    );
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/on-dev");
    let output = isolated(&mut Command::new("sh"))
        .arg(script)
        .args(args)
        .current_dir(&checkout)
        .env("PATH", path)
        .env("CIGEN_DEV_HOST", "local local-kind")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let log = fs::read_to_string(&log).unwrap_or_default();
    // A light run's own `lease list --json` (which light kinds there are) isn't this check's.
    let calls = (log.lines().map(str::trim))
        .filter(|line| *line != "lease list --json")
        .map(str::to_string)
        .collect();
    (calls, String::from_utf8(output.stderr).unwrap())
}

#[test]
fn a_whole_workspace_run_takes_the_workspace_lease_before_the_build_slot() {
    for args in [
        &["cargo", "test"][..],
        // After `--` the words are libtest's: its own `--test` picks no target.
        &["cargo", "test", "--workspace", "--", "--test"],
        &[
            "env",
            "CIGEN_UPDATE_GOLDEN=1",
            "cargo",
            "test",
            "--workspace",
        ],
        &["task", "test"],
    ] {
        let (calls, _) = calls(args, true);
        assert_eq!(
            calls,
            [
                "lease list",
                "lease run cigen-workspace-test",
                "lease run local-kind"
            ],
            "{args:?}"
        );
    }
}

#[test]
fn a_run_of_one_package_or_test_takes_only_the_build_slot() {
    for args in [
        &["cargo", "test", "-p", "mockci"][..],
        &["cargo", "test", "--package=mockci"],
        &["cargo", "test", "--test", "golden_fixtures"],
        &["cargo", "test", "--test=golden_fixtures"],
        &["cargo", "test", "--lib"],
        &["cargo", "clippy", "--workspace"],
        &["task", "clippy"],
    ] {
        let (calls, _) = calls(args, true);
        assert_eq!(calls, ["lease run local-kind"], "{args:?}");
    }
}

#[test]
fn without_the_kind_a_whole_run_goes_straight_on_with_a_note() {
    let (calls, stderr) = calls(&["cargo", "test", "--workspace"], false);
    assert_eq!(calls, ["lease list", "lease run local-kind"]);
    assert!(
        stderr.contains("no cigen-workspace-test lease kind here"),
        "{stderr}"
    );
}
