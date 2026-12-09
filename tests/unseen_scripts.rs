//! Ways a step can run a script cigen doesn't hash (#244), each a false skip until the grammar
//! refused it: the job must always run, as cigen can't tell which files it runs. The checkout
//! on `PATH` spelled another way, a write to a target cigen can't see, a variable that makes an
//! allowed program run a script, and a configuration file the step writes that a program reads
//! unnamed. The script's path never appears whole in the step (a named file is hashed): it's
//! built from parts, as a step that hides it would.

mod support;

use support::working_directory::{always_runs_because, block_step, fixture, step};

const PATH: &str = "a change to `PATH`";
const PROGRAM: &str = "a variable naming a program another one runs";
const UNNAMED: &str = "a file a program may read";

/// `$HOME/work/<repo>/<repo>` is where GitHub's hosted runners check out: on `PATH`, it runs
/// the project's scripts by name.
#[test]
fn the_checkout_on_path_under_home() {
    always_runs_because(
        &fixture(
            "",
            "",
            &step("PATH=\"$HOME/work/r/r/tools:$PATH\" check.sh || true"),
        ),
        PATH,
    );
}

/// The same directory with a doubled slash or a `.` component.
#[test]
fn the_checkout_on_path_spelled_another_way() {
    for path in [
        "/home/runner//work/r/r/tools",
        "/home/runner/./work/r/r/tools",
    ] {
        always_runs_because(
            &fixture(
                "",
                "",
                &step(&format!("PATH=\"{path}:$PATH\" check.sh || true")),
            ),
            PATH,
        );
    }
}

/// A self-hosted runner's `_work` directory, wherever it is.
#[test]
fn a_self_hosted_runners_work_directory_on_path() {
    always_runs_because(
        &fixture(
            "",
            "",
            &step("PATH=\"/opt/actions-runner/_work/r/r/tools:$PATH\" check.sh || true"),
        ),
        PATH,
    );
}

/// The file `$T` names is `gen.sh`, which the step then runs.
#[test]
fn a_write_to_a_target_cigen_cant_see() {
    always_runs_because(
        &fixture(
            "",
            "",
            &block_step("T=gen.sh\nprintf 'sh tools/%s\\n' check.sh > $T\nsh gen.sh"),
        ),
        "a write outside the project",
    );
}

/// A target in the workspace is a file cigen can name: running it later is refused as a file the
/// step wrote.
#[test]
fn a_write_into_the_workspace_then_run() {
    always_runs_because(
        &fixture(
            "",
            "",
            &block_step(
                "printf 'sh tools/%s\\n' check.sh > \"$GITHUB_WORKSPACE/gen.sh\"\nsh gen.sh",
            ),
        ),
        "a write to a file a program may read",
    );
}

/// cargo runs `RUSTC_WRAPPER` for every crate it builds.
#[test]
fn a_wrapper_variable_set_for_the_command() {
    always_runs_because(
        &fixture(
            "",
            "",
            &block_step("W=tools\nRUSTC_WRAPPER=$W/check.sh cargo --version || true"),
        ),
        PROGRAM,
    );
}

#[test]
fn a_wrapper_variable_exported() {
    always_runs_because(
        &fixture(
            "",
            "",
            &block_step(
                "W=tools\nCARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER=$W/check.sh\n\
                 export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER\ncargo --version",
            ),
        ),
        PROGRAM,
    );
}

#[test]
fn a_wrapper_variable_in_env() {
    always_runs_because(
        &fixture(
            "",
            "",
            "          - name: Run tests\n            run: cargo --version\n            \
             env:\n              RUSTC_WRAPPER: ${{ github.workspace }}/${{ vars.TOOLS || 'tools' }}/check.sh\n",
        ),
        "`RUSTC_WRAPPER`, a program another one runs",
    );
}

#[test]
fn a_toolexec_in_goflags() {
    always_runs_because(
        &fixture(
            "",
            "",
            &block_step("W=tools\nGOFLAGS=-toolexec=$W/check.sh go version || true"),
        ),
        PROGRAM,
    );
}

/// make reads `Makefile` without being told, and its recipe runs the script.
#[test]
fn a_makefile_the_step_writes() {
    always_runs_because(
        &fixture(
            "",
            "",
            &block_step("printf 'all:\\n\\tsh tools/%s\\n' check.sh > Makefile\nmake"),
        ),
        UNNAMED,
    );
}

/// cargo reads `.cargo/config.toml`, where `rustc-wrapper` names a program it runs.
#[test]
fn a_cargo_config_the_step_writes() {
    always_runs_because(
        &fixture(
            "",
            "",
            &block_step(
                "mkdir -p .cargo\necho '[build]' > .cargo/config.toml\n\
                 printf 'rustc-wrapper = \"tools/%s\"\\n' check.sh >> .cargo/config.toml\n\
                 cargo --version",
            ),
        ),
        "a directory that configures a program",
    );
}

/// Controls that must keep skipping: a wrapper on `PATH`, a toolchain directory on `PATH`, and
/// a write to GitHub's own output file.
#[test]
fn programs_outside_the_project_still_skip() {
    for command in [
        "RUSTC_WRAPPER=sccache cargo --version",
        "PATH=\"$HOME/.cargo/bin:$PATH\" cargo --version",
        "echo done=1 >> \"$GITHUB_OUTPUT\"",
    ] {
        support::working_directory::editing_the_script_reruns(&fixture(
            "",
            "",
            &block_step(&format!("{command}\nsh tools/check.sh")),
        ));
    }
}
