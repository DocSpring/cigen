//! The recheck of #293 found routes from a step to a committed script that the strict reader
//! didn't follow, each a false skip. Every test here runs the job, breaks the script it reaches,
//! and asserts the next run does the work again and fails: a write outside the project handed to
//! a program (N1), a command substitution after a write (N2), a write made from another
//! directory (N3), copies, links and git settings that put a committed directory where a program
//! reads it (N4), `-I` in a flag variable (N5), `<>` (N6), a config file no list named (N7), a
//! variable that names a config directory (N8), and a write while a background command runs.
//! The controls at the end keep skipping.

mod support;

use support::breaking::{BROKEN, COMMIT, breaking_reruns, hook_reruns, reruns};
use support::working_directory::{block_step, editing_the_script_reruns};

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
        "(sleep 1; sh gen.sh) & printf 'sh tools/%s\\n' check.sh > gen.sh\nwait $!",
        // The committed file runs nothing: the script is reached only through what the step
        // writes while the background command waits.
        &[("gen.sh", "true\n")],
        "tools/check.sh",
        BROKEN,
    );
}

/// Variables named before they're set, appended to or given a default (the nits). No command
/// names the script: `make` reaches it through the makefile the variable names, and the test
/// breaks the script, not the makefile (whose path is in the step's text).
#[test]
fn a_variable_named_before_it_is_set() {
    let makefile = [("tools/ci.mk", "all:\n\tsh tools/check.sh\n")];
    for command in [
        "export MAKEFILES\nMAKEFILES=tools/ci.mk\nmake all",
        "export MAKEFILES=tools/ci\nMAKEFILES+=.mk\nmake all",
        "export MAKEFILES=\"${M:-tools/ci.mk}\"\nmake all",
    ] {
        breaking_reruns(command, &makefile, "tools/check.sh", BROKEN);
    }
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
