//! The recheck of #293 found routes from a step to a committed script that the strict reader
//! didn't follow, each a false skip. Every test here runs the job, breaks the script it reaches,
//! and asserts the next run does the work again and fails: a write outside the project handed to
//! a program (N1), a command substitution after a write (N2), a write made from another
//! directory (N3), copies, links and git settings that put a committed directory where a program
//! reads it (N4), `-I` in a flag variable (N5), `<>` (N6), a config file no list named (N7), a
//! variable that names a config directory (N8), and a write while a background command runs.
//! The controls at the end keep skipping.

mod support;

use cigen_mockci::Outcome;
use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};
use support::working_directory::{block_step, editing_the_script_reruns};

fn fixture(command: &str, extra: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
             image: rust:latest\n        inputs: ['src/**']\n        steps:\n{}",
            block_step(command)
        ),
    )
    .write("tools/check.sh", "echo checked\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    for (path, text) in extra {
        repo.write(path, text);
    }
    repo.generate();
    repo
}

/// Runs the job, writes `broken` (a script that fails) over `path`, and runs again: the job
/// must do the work again, and fail.
fn breaking_reruns(command: &str, extra: &[(&str, &str)], path: &str, broken: &str) {
    let repo = fixture(command, extra);
    let mut sim = simulator(&repo);
    let first = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    let job = first.job("test");
    assert_eq!(job.result, Outcome::Success, "{first}");
    assert!(job.ran(TEST_STEP), "{first}");
    repo.write(path, broken);
    let run = sim
        .run(WORKFLOW, &push(&repo.commit("break the script")))
        .unwrap();
    let job = run.job("test");
    assert!(
        job.ran(TEST_STEP),
        "false skip: {path} changed\n{command}\n{run}"
    );
    assert_eq!(job.result, Outcome::Failure, "{command}\n{run}");
}

const BROKEN: &str = "echo broken\nexit 1\n";

fn reruns(command: &str) {
    breaking_reruns(command, &[], "tools/check.sh", BROKEN);
}

/// N1: a file written outside the project, from text naming a committed script, and handed to a
/// program through a variable.
#[test]
fn a_write_outside_the_project_handed_to_a_program() {
    reruns(
        "printf 'all:\\n\\tsh tools/%s\\n' check.sh > \"$RUNNER_TEMP/ci.mk\"\n\
         MAKEFILES=$RUNNER_TEMP/ci.mk make all",
    );
    reruns(
        "printf 'all:\\n\\tsh tools/%s\\n' check.sh > \"$HOME/x.mk\"\nMAKEFILES=$HOME/x.mk make all",
    );
    reruns("printf 'all:\\n\\tsh tools/%s\\n' check.sh > /tmp/ci.mk\nmake -f /tmp/ci.mk all");
    reruns(
        "printf 'import subprocess\\nif subprocess.run([\"sh\", \"tools/%s\"]).returncode:\\n    raise SystemExit(1)\\n' \
         check.sh > \"$RUNNER_TEMP/sitecustomize.py\"\nPYTHONPATH=$RUNNER_TEMP python3 -c pass",
    );
}

/// N2: a substitution's commands run like any others after a write.
#[test]
fn a_command_substitution_after_a_write() {
    reruns("printf 'sh tools/%s\\n' check.sh > gen.sh\nout=$(sh gen.sh)\necho \"$out\"");
    reruns("printf 'sh tools/%s\\n' check.sh > gen.sh\ntest \"$(sh gen.sh)\" = checked");
    reruns("printf 'all:\\n\\tsh tools/%s\\n' check.sh > Makefile\nout=$(make -s)\necho \"$out\"");
    reruns(
        "run() { sh gen.sh; }\nprintf 'sh tools/%s\\n' check.sh > gen.sh\nout=$(run)\necho \"$out\"",
    );
}

/// N3: a write made from inside `.git` names the bare `config`.
#[test]
fn a_write_from_another_directory() {
    reruns(
        "cd .git\nprintf '[alias]\\n\\tcheck = !sh tools/%s\\n' check.sh >> config\ncd ..\ngit check",
    );
    reruns(
        "pushd .git\nprintf '[alias]\\n\\tcheck = !sh tools/%s\\n' check.sh >> config\npopd\ngit check",
    );
}

const HOOK: &str = "#!/bin/sh\nsh tools/check.sh\n";
const COMMIT: &str = "git -c user.email=a@b -c user.name=a commit --allow-empty -q -m x";

fn hook_reruns(command: &str) {
    breaking_reruns(
        &format!("chmod +x hooks/pre-commit\n{command}"),
        &[("hooks/pre-commit", HOOK)],
        "hooks/pre-commit",
        "#!/bin/sh\necho broken\nexit 1\n",
    );
}

/// N4: a hooks directory in the checkout (not a file cigen hashes) set or copied where git reads
/// it.
#[test]
fn a_committed_directory_put_where_git_reads_it() {
    hook_reruns(&format!("git config core.hooksPath hooks\n{COMMIT}"));
    hook_reruns(&format!("git -c core.hooksPath=hooks {}", &COMMIT[4..]));
    hook_reruns(&format!(
        "git config --file .git/config core.hooksPath hooks\n{COMMIT}"
    ));
    hook_reruns(&format!(
        "cp hooks/pre-commit .git/hooks/pre-commit\n{COMMIT}"
    ));
    hook_reruns(&format!("cp -r hooks/. .git/hooks/\n{COMMIT}"));
}

/// N5: `-I` names a directory in the checkout that perl loads a module from.
#[test]
fn an_include_directory_in_a_flag_variable() {
    breaking_reruns(
        "PERL5OPT=\"-Itools -Mrun_me\" perl -e 1",
        &[(
            "tools/run_me.pm",
            "system('sh tools/check.sh') == 0 or die;\n1;\n",
        )],
        "tools/check.sh",
        BROKEN,
    );
}

/// N6: `<>` opens its file for writing too.
#[test]
fn a_read_write_redirection_writes() {
    reruns("printf 'all:\\n\\tsh tools/%s\\n' check.sh 1<>Makefile\nmake all");
}

/// N7: any file but a log or report may be read by a program, listed or not.
#[test]
fn a_config_file_no_list_names() {
    reruns("printf 'all:\\n\\tsh tools/%s\\n' check.sh > GNUmakefile\nmake all");
    reruns("printf 'all:\\n\\tsh tools/%s\\n' check.sh > rules.mk\nmake -f rules.mk all");
}

/// N8: `XDG_CONFIG_HOME` names a committed directory git reads its config from.
#[test]
fn a_variable_that_names_a_config_directory() {
    breaking_reruns(
        "XDG_CONFIG_HOME=cfg git check",
        &[("cfg/git/config", "[alias]\n\tcheck = !sh tools/check.sh\n")],
        "tools/check.sh",
        BROKEN,
    );
}

/// A write while a command sent to the background may still be running it.
#[test]
fn a_write_while_a_background_command_runs() {
    breaking_reruns(
        "sh gen.sh & printf 'sh tools/%s\\n' check.sh > gen.sh\nwait $!",
        &[("gen.sh", "sh tools/check.sh\n")],
        "tools/check.sh",
        BROKEN,
    );
}

/// Variables named before they're set, appended to or given a default (the nits).
#[test]
fn a_variable_named_before_it_is_set() {
    reruns("export MAKEFILES\nMAKEFILES=tools/ci.mk\nmake all || true\nsh tools/check.sh");
    reruns("X=tools/check\nX+=.sh\nsh tools/check.sh");
    reruns("sh \"${X:-tools/check.sh}\"");
}

/// What a step commonly writes or sets keeps the job skipping.
#[test]
fn common_writes_and_settings_still_skip() {
    for command in [
        "echo done=1 >> $GITHUB_OUTPUT\nsh tools/check.sh",
        "sh tools/check.sh 2>&1 | tee check.log\nsh tools/check.sh",
        "echo x > report.txt\nsh tools/check.sh",
        "echo x > /dev/null\nsh tools/check.sh",
        "git config user.name ci\nsh tools/check.sh",
        "git -c user.email=a@b log -1 --oneline\nsh tools/check.sh",
        "TZ=Europe/London sh tools/check.sh",
        "GIT_CONFIG_NOSYSTEM=1 sh tools/check.sh",
        "BUNDLE_PATH=$PWD/vendor/bundle sh tools/check.sh",
    ] {
        editing_the_script_reruns(&support::working_directory::fixture(
            "",
            "",
            &block_step(command),
        ));
    }
}
