//! False skips from the seventh review of #126, each proven with real bash in mockci: a step
//! that got past the raw-text check went to a walker that assumed it couldn't move. Every step's
//! script now goes through the strict grammar, which refuses each of these, so the job runs.

mod support;

use support::working_directory::{
    always_runs_because, always_runs_warning, block_step, fixture, job_hash,
};

/// The job always runs, and generate's warning holds `why`.
fn runs(extra: &str, steps: &str, files: &[(&str, &str)], why: &str) {
    let repo = fixture("", extra, steps);
    for (path, contents) in files {
        repo.write(path, contents);
    }
    repo.generate();
    always_runs_because(&repo, why);
}

#[test]
fn an_alias_holding_a_move_always_runs() {
    let command = "shopt -s expand_aliases\nX=c\nalias go=\"${X}d\"\ngo tools\nsh check.sh";
    runs("", &block_step(command), &[], "`shopt`");
}

#[test]
fn a_debug_trap_holding_a_move_always_runs() {
    let command = "X=c\ntrap '${X}d tools; trap - DEBUG' DEBUG\ntrue\nsh check.sh";
    runs("", &block_step(command), &[], "a `trap`");
}

#[test]
fn lastpipe_however_it_is_spelled_always_runs() {
    for command in [
        "X=c\nshopt -s last''pipe\ntrue | ${X}d tools\nsh check.sh",
        "X=c\nO=lastpip\nshopt -s ${O}e\ntrue | ${X}d tools\nsh check.sh",
    ] {
        runs("", &block_step(command), &[], "`shopt`");
    }
}

#[test]
fn a_mapfile_callback_always_runs() {
    let command = "X=c\nmapfile -c 1 -C \"${X}d tools; :\" arr < tools/sub/README.md\nsh check.sh";
    runs("", &block_step(command), &[], "`mapfile`");
}

/// `<<` in arithmetic is a shift, not a here-doc that hides the lines after it.
#[test]
fn an_arithmetic_shift_doesnt_hide_a_move() {
    let command = "X=c\necho $((1<<true))\n${X}d tools\ntrue\nsh check.sh";
    runs("", &block_step(command), &[], "an arithmetic expansion");
}

#[test]
fn a_here_doc_with_a_spaced_delimiter_always_runs() {
    let command = "cat <<\"true x\"\nhi\ntrue x\nX=c\n${X}d tools\ntrue\nsh check.sh";
    // The body ends at the line `true x`, so the `${X}d` after it is read, and refused.
    runs(
        "",
        &block_step(command),
        &[],
        "a command word cigen can't read",
    );
}

#[test]
fn bash_env_in_a_jobs_env_always_runs() {
    runs(
        "        env:\n          BASH_ENV: tools/env.sh\n",
        &block_step("sh check.sh"),
        &[("tools/env.sh", "X=c; ${X}d tools\n")],
        "`BASH_ENV` set in an `env:`",
    );
}

#[test]
fn bash_env_written_to_github_env_always_runs() {
    let prepare =
        block_step("echo BASH_ENV=tools/env.sh >> \"$GITHUB_ENV\"").replace("Run tests", "Prepare");
    runs(
        "",
        &format!("{prepare}{}", block_step("sh check.sh")),
        &[("tools/env.sh", "X=c; ${X}d tools\n")],
        "a startup file variable",
    );
}

fn shell_step(shell: &str, command: &str) -> String {
    format!(
        "          - run:\n              name: Run tests\n              shell: {shell}\n              command: |\n                {command}\n"
    )
}

#[test]
fn a_shell_that_starts_elsewhere_always_runs() {
    runs(
        "",
        &shell_step("env -C tools bash -e {0}", "sh check.sh"),
        &[],
        "a `shell:` cigen doesn't read",
    );
    runs(
        "        github:\n          defaults:\n            run:\n              shell: env -C tools bash -e {0}\n",
        &block_step("sh check.sh"),
        &[],
        "a `shell:` cigen doesn't read",
    );
}

/// mockci doesn't run PowerShell, so only the warning is checked.
#[test]
fn a_powershell_call_operator_always_runs() {
    let steps = shell_step("pwsh", "& ('Set-Loc'+'ation') tools; bash check.sh");
    let warning = always_runs_warning(&fixture("", "", &steps)).expect("a warning");
    assert!(warning.contains("PowerShell or cmd script"), "{warning}");
}

/// A PowerShell or cmd script cigen can't read never gives a hash that can match: it warns, or
/// editing the script changes the hash.
#[test]
fn powershell_and_cmd_scripts_never_skip_on_an_edit() {
    for (shell, command) in [
        ("pwsh", "& ('Set-Loc'+'ation') tools; bash check.sh"),
        (
            "pwsh",
            "$ExecutionContext.SessionState.Path.SetLocation('tools'); bash check.sh",
        ),
        ("cmd", "for %%d in (tools) do %%~fd\\..\\check.cmd"),
    ] {
        let steps = shell_step(shell, command);
        let config = format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n{steps}"
        );
        let hash = |body: &str| {
            job_hash(&[
                (".cigen/config.yml", &config),
                ("tools/check.sh", body),
                ("tools/check.ps1", body),
                ("src/lib.rs", "x"),
            ])
        };
        let warning = always_runs_warning(&fixture("", "", &steps));
        assert!(
            warning.is_some() || hash("one\n") != hash("two\n"),
            "{command}: a false skip"
        );
    }
}
