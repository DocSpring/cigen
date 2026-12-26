//! STATUS known problem 58: a script restored from a cache or an artifact outside a temporary
//! directory wasn't seen. A restore anywhere outside the project (`~/.cache/d`, `/opt/d`) is now
//! noted like one into `/tmp`, so a later word under it makes the job always run. A step cigen
//! doesn't model may write anywhere outside the project (a third-party cache, a fork of
//! `actions/cache`, a restore whose `path:` it can't place, CircleCI's `restore_cache` and orb
//! steps), so after one a command that names a path outside the project makes the job always run,
//! unless it's a utility that never runs its operands.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::{always_runs_because, always_runs_warning};

/// What generate says of a word under a restored directory.
const RESTORED: &str =
    "a path under a directory outside the project a cache or an artifact restored";

/// What generate says of a path outside the project a command names after a step cigen doesn't
/// model.
const AFTER_FOREIGN: &str = "a path outside the project, named by a program other than a file utility after a step that may have written anywhere there";

/// A GitHub job with `src/**` as inputs that runs `before` (steps, each a list item), then
/// `command` as its tests.
fn github(before: &str, command: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n{before}          - run:\n              name: Run tests\n              \
             command: '{command}'\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("tools/build.sh", "echo build\n");
    repo
}

/// A restore by `uses` into `path`, as a step.
fn restore(uses: &str, path: &str) -> String {
    let key = if uses.contains("download-artifact") {
        "name: tools"
    } else {
        "key: tools-${{ hashFiles('tools/**') }}"
    };
    format!(
        "          - uses: {uses}\n            with:\n              path: {path}\n              {key}\n"
    )
}

/// The ways a later step runs or reads `dir/build.sh`.
fn runs(dir: &str) -> Vec<String> {
    [
        "{d}/build.sh",
        "sh {d}/build.sh",
        "sudo {d}/build.sh",
        "bash -o pipefail {d}/build.sh",
        "cat {d}/build.sh",
    ]
    .iter()
    .map(|form| form.replace("{d}", dir))
    .collect()
}

/// A cache or an artifact restored into the home directory or elsewhere outside the project
/// holds files cigen never saw: a later word under it makes the job always run, as one into
/// `/tmp` does. `~` and the runner's home are one place, and a path built from `$HOME` is
/// refused for its variable.
#[test]
fn a_restore_outside_the_project_always_runs() {
    let cases = [
        (
            "~/.cache/tools",
            vec![
                "~/.cache/tools",
                "$HOME/.cache/tools",
                "/home/runner/.cache/tools",
            ],
        ),
        ("/home/runner/.cache/tools", vec!["~/.cache/tools"]),
        ("~/.cache/tools/*.sh", vec!["~/.cache/tools"]),
        ("/opt/tools", vec!["/opt/tools"]),
        // A list: each line is a restore.
        (
            "|\n                src/gen\n                /opt/tools",
            vec!["/opt/tools"],
        ),
    ];
    for uses in ["actions/cache@v4", "actions/cache/restore@v4"] {
        for (path, dirs) in &cases {
            for dir in dirs {
                for command in runs(dir) {
                    let repo = github(&restore(uses, path), &command);
                    // A path built from a variable may be refused for the variable first.
                    let warning = always_runs_warning(&repo).unwrap_or_default();
                    if dir.contains('$') && support::says_refused(&warning) {
                        continue;
                    }
                    always_runs_because(&repo, RESTORED);
                }
            }
        }
    }
}

/// A restore cigen can't place may land anywhere: after it, a script run by a path outside the
/// project makes the job always run.
#[test]
fn a_restore_cigen_cannot_place_may_land_anywhere() {
    for path in [
        "${{ steps.dirs.outputs.tools }}",
        "$TOOLS/bin",
        "/**/tools",
        "|\n                src/gen\n                ${{ env.TOOLS }}",
    ] {
        for command in ["/opt/tools/build.sh", "bash -o pipefail ~/tools/build.sh"] {
            let repo = github(&restore("actions/cache@v4", path), command);
            always_runs_because(&repo, AFTER_FOREIGN);
        }
    }
}

/// An action cigen doesn't model may write anywhere outside the project: a third-party cache, a
/// fork of `actions/cache` and a JavaScript action. After one, a script run by a path outside
/// the project makes the job always run.
#[test]
fn an_action_cigen_does_not_model_may_write_anywhere() {
    for action in [
        "          - uses: Swatinem/rust-cache@v2\n",
        "          - uses: someone/cache@v4\n            with: { path: /tmp/tools, key: tools }\n",
        "          - uses: actions/github-script@v7\n            with: { script: 'console.log(1)' }\n",
    ] {
        for command in [
            "/opt/tools/build.sh",
            "~/tools/build.sh",
            "sudo /opt/tools/build.sh",
            "bash -o pipefail /tmp/tools/build.sh",
            "deno run /opt/tools/x.ts",
            "python3 ~/tools/x.py",
            // Any program may run what a word names: an operand, an option's value or a
            // variable's.
            "tsx /opt/tools/x.ts",
            "npx ts-node ~/tools/x.ts",
            "java -jar ~/tools/x.jar",
            "node -r /opt/tools/hook.js app.js",
            "make -f ~/tools/Makefile",
            "make INCLUDE=/opt/tools/x.mk",
            "perl -I/opt/tools tools/x.pl",
            // `tar` and `install` may run a program they're given.
            "tar -I ~/tools/zstd -xf x.tar",
            "install -s --strip-program=~/tools/x a b",
        ] {
            let repo = github(action, command);
            always_runs_because(&repo, AFTER_FOREIGN);
        }
    }
}

/// What cigen models leaves later steps as they were: the checkout, a setup action and a cache
/// into the project, then a program from outside the project; and a program on `PATH`, a
/// system program or a project script after an action it doesn't model.
#[test]
fn steps_cigen_models_and_scripts_in_the_project_still_skip() {
    for before in [
        "          - uses: actions/checkout@v4\n",
        "          - uses: actions/setup-node@v4\n            with: { node-version: 22 }\n",
        &restore("actions/cache@v4", "target"),
    ] {
        let repo = github(before, "/opt/tools/build.sh");
        assert_eq!(always_runs_warning(&repo), None, "{before}");
    }
    for command in [
        "echo test",
        "/usr/bin/env true",
        // Utilities that never run their operands.
        "sudo mkdir -p ~/.ssh",
        "cat ~/tools/build.sh",
        "grep -c build /dev/null",
        "sh tools/build.sh",
        "./tools/build.sh",
        "sh \"$GITHUB_WORKSPACE/tools/build.sh\"",
    ] {
        let repo = github("          - uses: Swatinem/rust-cache@v2\n", command);
        assert_eq!(always_runs_warning(&repo), None, "{command}");
    }
    let repo = github(&restore("actions/cache@v4", "~/.cache/tools"), "echo test");
    assert_eq!(always_runs_warning(&repo), None);
}

/// A local composite action's steps are read as the job's own: one that runs only what cigen
/// models leaves later steps as they were.
#[test]
fn a_local_composite_action_is_read_step_by_step() {
    let repo = github(
        "          - uses: ./.github/actions/setup\n",
        "/opt/tools/build.sh",
    );
    repo.write(
        ".github/actions/setup/action.yml",
        "name: setup\nruns:\n  using: composite\n  steps:\n    - run: echo setup\n      shell: bash\n",
    );
    assert_eq!(always_runs_warning(&repo), None);
}

/// A local action that isn't composite runs code whose writes cigen doesn't read: after it, a
/// script run by a path outside the project makes the job always run.
#[test]
fn a_local_javascript_action_may_write_anywhere() {
    let repo = github(
        "          - uses: ./.github/actions/setup\n",
        "/opt/tools/build.sh",
    );
    repo.write(
        ".github/actions/setup/action.yml",
        "name: setup\nruns:\n  using: node20\n  main: index.js\n",
    )
    .write(".github/actions/setup/index.js", "console.log(1)\n");
    always_runs_because(&repo, AFTER_FOREIGN);
}

/// A CircleCI job that runs `before` (steps, each a list item), then `command`.
fn circleci(before: &str, command: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: cimg/base:current\n        \
             inputs: ['src/**']\n        steps:\n{before}          - run: '{command}'\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo
}

/// On CircleCI, `restore_cache` writes where a save recorded and an orb's command may write
/// anywhere, so a later script run by a path outside the project makes the job always run.
/// CircleCI's own steps, `attach_workspace` among them, and a program on `PATH` leave the job as
/// it was.
#[test]
fn circleci_restores_and_orb_steps_always_run() {
    let restore = "          - restore_cache: { keys: [tools-v1] }\n";
    let orb = "          - node/install-packages\n";
    let when = "          - when:\n              condition: true\n              steps: [node/install-packages]\n";
    for before in [restore, orb, when] {
        let warning = always_runs_warning(&circleci(before, "/opt/tools/build.sh"));
        assert!(
            warning
                .as_deref()
                .is_some_and(|warning| warning.contains(AFTER_FOREIGN)),
            "{before}: {warning:?}"
        );
    }
    for (before, command) in [
        ("          - checkout\n", "/opt/tools/build.sh"),
        (
            "          - save_cache: { key: v1, paths: [~/x] }\n",
            "/opt/tools/build.sh",
        ),
        // What the jobs it needs persisted, whose hashes are in its own.
        (
            "          - attach_workspace: { at: ~/ws }\n",
            "~/ws/build.sh",
        ),
        (restore, "echo test"),
    ] {
        assert_eq!(
            always_runs_warning(&circleci(before, command)),
            None,
            "{before}"
        );
    }
}

/// The project's own command (`.cigen/commands/`) is read step by step as the job's own, so
/// calling it writes nothing cigen doesn't see. An orb step inside one still may, and so does
/// `restore_cache`.
#[test]
fn circleci_project_commands_are_read_as_the_jobs_own_steps() {
    let with_command = |before: &str, command: &str, body: &str| {
        let repo = circleci(before, command);
        repo.write(".cigen/commands/set_vars.yml", body);
        repo
    };
    let plain = "description: sets a value\nsteps:\n  - run: echo set\n";
    let remote = "          - set_vars\n          - setup_remote_docker: { version: edge }\n";
    for (before, command) in [
        (
            remote,
            "echo \"$TOKEN\" | docker login -u \"$USER\" --password-stdin",
        ),
        (remote, "docker manifest inspect \"$IMAGE\""),
        (
            "          - set_vars\n",
            "docker login -u \"$USER\" --password-stdin",
        ),
        (
            "          - set_vars: {}\n",
            "docker manifest inspect \"$IMAGE\"",
        ),
    ] {
        assert_eq!(
            always_runs_warning(&with_command(before, command, plain)),
            None,
            "{before} {command}"
        );
    }
    // What the command's own steps do still counts.
    for (before, body) in [
        (
            "          - set_vars\n",
            "description: installs\nsteps:\n  - node/install-packages\n",
        ),
        (
            "          - set_vars\n",
            "description: restores\nsteps:\n  - restore_cache: { keys: [tools-v1] }\n",
        ),
    ] {
        let warning = always_runs_warning(&with_command(before, "/opt/tools/build.sh", body));
        assert!(
            warning
                .as_deref()
                .is_some_and(|w| w.contains(AFTER_FOREIGN)),
            "{body}: {warning:?}"
        );
    }
    // A real outside path after `setup_remote_docker` still refuses, after an orb step.
    let orb = "          - node/install-packages\n          - setup_remote_docker\n";
    let warning = always_runs_warning(&with_command(orb, "docker login -u \"$USER\"", plain));
    assert!(
        warning
            .as_deref()
            .is_some_and(|w| w.contains(AFTER_FOREIGN)),
        "{warning:?}"
    );
}
