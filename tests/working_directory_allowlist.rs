//! cigen follows only the shell it models exactly (sequences, `&&` and `||` lists, `if`,
//! subshells, `pushd` and `popd`): a change of directory anywhere else makes the job always run.
//! And what it does follow, it follows without false alarms.

mod support;

use support::working_directory::{
    always_runs_because, always_runs_warning, block_step, editing_reruns,
    editing_the_script_reruns, fixture, fixture_in, job_hash, step, with_bash,
};

/// Why a loop, `case`, group or function with a move inside is refused.
const INSIDE: &str = "a change of directory or `set` inside a loop, `case`, group or function";

/// `step` with `command` in single quotes, so YAML keeps it as written.
fn quoted_step(command: &str) -> String {
    step(&format!("'{}'", command.replace('\'', "''")))
}

/// The job keeps its skip flow (no warning), and editing `script` reruns it. `also` are the
/// paths the script has from the other places the command may run it in.
fn followed(command: &str, script: &str, also: &[&str]) {
    let repo = fixture_in("", "", "", &quoted_step(command), script);
    for path in also {
        repo.write(path, "echo checking\n");
    }
    assert_eq!(always_runs_warning(&repo), None, "{command}");
    editing_reruns(&repo, script);
}

/// A `cd` that may not run (an `if` or a `&&` whose test fails) leaves the script in either
/// place, so a later `cd` is placed from both.
#[test]
fn a_cd_that_may_not_run_is_followed_from_both_places() {
    for command in [
        r#"if [ -n "$UNSET" ]; then cd src; fi; mkdir -p out/x; cd out/x; sh ../../tools/check.sh"#,
        r#"test -n "$UNSET" && cd src; mkdir -p out/x && cd out/x && sh ../../tools/check.sh"#,
    ] {
        followed(command, "tools/check.sh", &["src/tools/check.sh"]);
    }
    followed("test -d app && cd app; sh x.sh", "x.sh", &["app/x.sh"]);
    followed(
        "test -d app/web && cd app/web; mkdir -p out && cd out && sh ../x.sh",
        "x.sh",
        &["app/web/x.sh"],
    );
}

/// A `cd` inside a loop, a function, a `case`, a group or a list sent to the background: the
/// strict grammar reads those only when nothing in them moves, so the job always runs.
#[test]
fn a_cd_beside_a_loop_or_a_function_always_runs() {
    for (command, why) in [
        (
            "cd tools/sub; for i in 1 2; do cd ..; done; sh check.sh",
            INSIDE,
        ),
        (
            "cd tools/sub; while false; do cd ..; done; sh check.sh",
            INSIDE,
        ),
        (
            "cd tools/sub; until true; do cd ..; done; sh check.sh",
            INSIDE,
        ),
        ("cd tools/sub; f() { cd ..; }; f; sh check.sh", INSIDE),
        // Never called, but cigen doesn't track calls.
        ("f() { cd tools; }; sh tools/check.sh", INSIDE),
        (
            "function f { cd tools; }; sh tools/check.sh",
            "a function written with `function`",
        ),
        ("case $X in a) cd tools ;; esac; sh check.sh", INSIDE),
        ("{ cd tools; }; sh check.sh", INSIDE),
        // A list sent to the background runs in a subshell, the `cd` with it.
        (
            "mkdir -p out; cd out && echo bg & sh ../tools/check.sh",
            "a move or `exit` sent to the background",
        ),
    ] {
        let repo = fixture("", "", &quoted_step(command));
        let warning = always_runs_warning(&repo).expect(command);
        assert!(warning.contains(why), "{command}: {warning}");
    }
    always_runs_because(
        &fixture(
            "",
            "",
            &quoted_step("cd tools/sub; for i in 1 2; do cd ..; done; sh check.sh"),
        ),
        INSIDE,
    );
}

/// Other ways to change directory, or to run in another one, that cigen doesn't follow.
#[test]
fn other_changes_of_directory_always_run() {
    always_runs_because(
        &fixture("", "", &quoted_step(". ./tools/enter.sh && sh check.sh")),
        "a sourced script",
    );
    for (command, why) in [
        (
            "env -C tools sh check.sh",
            "another command's directory option",
        ),
        ("alias go='cd tools'; go; sh check.sh", "an alias"),
        (
            "CDPATH=tools cd sub; sh ../check.sh",
            "a variable `cd` reads",
        ),
        ("make -C tools", "another command's directory option"),
        (
            "make --directory=tools",
            "another command's directory option",
        ),
        (
            "git -C tools status && sh tools/check.sh",
            "another command's directory option",
        ),
    ] {
        let repo = fixture("", "", &quoted_step(command));
        let warning = always_runs_warning(&repo).expect(command);
        assert!(warning.contains(why), "{command}: {warning}");
    }
}

/// Redirections, continued lines, comments, a step named after a `cd`, and a path from the top
/// of the repository: all followed, with no warning.
#[test]
fn what_cigen_follows_gives_no_warning() {
    for command in [
        "pushd tools > /dev/null && sh check.sh && popd > /dev/null",
        "cd tools && \\\n  sh check.sh",
        "# cd somewhere else first\ncd tools && sh check.sh # then cd back",
        r#"cd "$(git rev-parse --show-toplevel)/tools" && sh check.sh"#,
    ] {
        let step = block_step(command);
        let step = if command.starts_with("pushd") {
            with_bash(&step)
        } else {
            step
        };
        let repo = fixture("", "", &step);
        assert_eq!(always_runs_warning(&repo), None, "{command}");
        editing_the_script_reruns(&repo);
    }
    let named = "          - run:\n              name: cd into tools and check\n              \
                 command: sh tools/check.sh\n";
    assert_eq!(always_runs_warning(&fixture("", "", named)), None);
}

/// A `cd` back up after one that may fail: `..` from where the script may be.
#[test]
fn a_cd_back_up_after_one_that_may_fail_is_placed_from_each() {
    let hash = |script: &str| {
        let config = "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
                      image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
                      - run:\n              name: Run tests\n              \
                      command: cd tools/sub && cd .. && sh check.sh\n";
        job_hash(&[
            ("cigen.yml", config),
            ("tools/check.sh", script),
            ("tools/sub/README.md", "below tools\n"),
            ("src/lib.rs", "pub fn one() {}\n"),
        ])
    };
    assert_ne!(hash("echo checking\n"), hash("echo checking harder\n"));
}

/// An `if` fails where its branch's last command failed, so a `||` after `fi` runs from there.
#[test]
fn a_cd_after_an_if_that_failed_is_followed() {
    let hash = |script: &str| {
        let config = "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
                      image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
                      - run:\n              name: Run tests\n              \
                      command: 'if true; then cd a/b; else cd c/d; fi || mkdir -p out && cd out && sh ../tools/check.sh'\n";
        job_hash(&[
            ("cigen.yml", config),
            ("tools/check.sh", script),
            ("tools/sub/README.md", "below tools\n"),
            ("src/lib.rs", "pub fn one() {}\n"),
        ])
    };
    assert_ne!(hash("echo checking\n"), hash("echo checking harder\n"));
}
