//! The first review of #244's fix found ways around its own rules, each a false skip: a loop or
//! function that runs a command before the write it repeats, a write that leaves the project or
//! replaces a program outside it, git's own configuration, and variables the first list missed.
//! Each job must now always run. The controls (GitHub's output files unquoted, a log in the
//! project, an install directory in the checkout) keep skipping.

mod support;

use support::working_directory::{
    always_runs_because, block_step, editing_the_script_reruns, fixture,
};

const UNNAMED: &str = "a file a program may read";
const OUTSIDE: &str = "a write outside the project";

fn always_runs(command: &str, why: &str) {
    always_runs_because(&fixture("", "", &block_step(command)), why);
}

/// The loop's second pass runs `make` after its first pass wrote the Makefile.
#[test]
fn a_loop_that_writes_a_makefile_after_running_make() {
    always_runs(
        "for i in 1 2; do\n  make || true\n  printf 'all:\\n\\tsh tools/%s\\n' check.sh > Makefile\ndone",
        UNNAMED,
    );
    always_runs(
        "n=0\nwhile [ \"$n\" -lt 2 ]; do\n  cargo --version\n  mkdir -p .cargo\n  \
         printf '[build]\\nrustc-wrapper = \"tools/%s\"\\n' check.sh > .cargo/config.toml\n  \
         n=2\ndone",
        "a directory that configures a program",
    );
}

/// #126's rule for a file the step wrote and then runs has the same gap in a loop.
#[test]
fn a_loop_that_runs_a_file_it_writes_later() {
    always_runs(
        "for i in 1 2; do\n  sh gen.sh || true\n  printf 'sh tools/%s\\n' check.sh > gen.sh\ndone",
        "a write to a file a program may read",
    );
}

/// A function defined before a write, and called after it.
#[test]
fn a_function_called_after_a_write() {
    always_runs(
        "run() { sh gen.sh; }\nprintf 'sh tools/%s\\n' check.sh > gen.sh\nrun",
        "a write to a file a program may read",
    );
}

/// A write that climbs out of the workspace, or names a program outside it, replaces a program
/// an allowed command runs.
#[test]
fn a_write_to_a_program_outside_the_project() {
    always_runs(
        "mkdir -p \"$HOME/.cargo/bin\"\nprintf '#!/bin/sh\\nsh tools/%s\\n' check.sh \
         > \"$GITHUB_WORKSPACE/../../../.cargo/bin/rustfmt\"\ncargo fmt --version || true",
        OUTSIDE,
    );
    always_runs(
        "printf '#!/bin/sh\\nsh tools/%s\\n' check.sh > /home/runner/.cargo/bin/rustfmt || true\n\
         cargo fmt --version || true",
        OUTSIDE,
    );
    always_runs(
        "printf 'sh tools/%s\\n' check.sh | tee ~/.cargo/bin/rustfmt || true\ncargo --version",
        OUTSIDE,
    );
}

/// git reads `.git/config` and runs `.git/hooks/*` unnamed.
#[test]
fn a_write_to_gits_own_configuration() {
    always_runs(
        "printf '[core]\\n\\tpager = sh tools/%s\\n' check.sh >> .git/config\ngit log -1 --oneline",
        "a directory that configures a program",
    );
    always_runs(
        "printf '[core]\\n\\tpager = sh tools/%s\\n' check.sh >> \"$GITHUB_WORKSPACE/.git/config\"\n\
         git log -1 --oneline",
        "a directory that configures a program",
    );
    always_runs(
        "printf 'sh tools/%s\\n' check.sh > .git/hooks/pre-commit\ngit status --short",
        "a directory that configures a program",
    );
}

/// Variables the first list missed, and a script handed to a program through any variable.
#[test]
fn more_variables_that_run_a_script() {
    for command in [
        "W=tools\nRUSTFLAGS=@$W/args cargo --version || true",
        "W=tools\nCARGO_ENCODED_RUSTDOCFLAGS=-Clinker=$W/check.sh cargo --version || true",
        "W=tools\nTARGET_CC=$W/check.sh cargo --version || true",
        "W=tools\nGOCACHEPROG=$W/check.sh go version || true",
        "W=tools\nNODE_OPTIONS=\"--require ./$W/check.js\" node --version || true",
        "CARGO_HOME=ch cargo --version || true",
    ] {
        always_runs(command, "");
    }
    always_runs(
        "W=tools\nSCRIPT=$W/check.sh\nexport SCRIPT\nmake || true",
        "a file that may be in the checkout",
    );
}

/// Writes to GitHub's files and to logs in the project, and an install directory in the checkout,
/// keep the job skipping.
#[test]
fn common_writes_and_settings_still_skip() {
    for command in [
        "echo done=1 >> $GITHUB_OUTPUT\nsh tools/check.sh",
        "echo '## done' >> $GITHUB_STEP_SUMMARY || true\nsh tools/check.sh",
        "echo x > \"$GITHUB_WORKSPACE/out.log\"\nsh tools/check.sh",
        "cargo test 2>&1 | tee test.log\nsh tools/check.sh",
        "echo x > /dev/null\nsh tools/check.sh",
        "BUNDLE_PATH=$PWD/vendor/bundle sh tools/check.sh",
        "TZ=Europe/London sh tools/check.sh",
    ] {
        editing_the_script_reruns(&fixture("", "", &block_step(command)));
    }
}
