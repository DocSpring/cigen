//! Where a script really is after each move, or an always-run job when cigen can't tell:
//! directories the script creates, `cd`s inside quoted scripts and substitutions, the workspace
//! followed by something cigen can't place, subshells, `pushd`, `popd` and `cd -`, paths outside
//! the project on GitHub, and Windows shells' backslashes. Whatever cigen doesn't model makes
//! the job always run; nothing may leave it skipping.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::{
    SCRIPT, always_runs_because, always_runs_warning, editing_the_script_reruns, fixture, job_hash,
    step, with_bash,
};

/// `step` with `command` in single quotes, so YAML keeps it as written, under bash when it uses
/// `pushd` or `popd`.
fn quoted_step(command: &str) -> String {
    let step = step(&format!("'{}'", command.replace('\'', "''")));
    if command.contains("pushd") || command.contains("popd") {
        with_bash(&step)
    } else {
        step
    }
}

/// The job keeps its skip flow (no warning), and editing the script reruns it.
fn followed(command: &str) {
    let repo = fixture("", "", &quoted_step(command));
    assert_eq!(always_runs_warning(&repo), None, "{command}");
    editing_the_script_reruns(&repo);
}

#[test]
fn a_directory_the_script_creates_is_searched() {
    for command in [
        "mkdir -p out && cd out && sh ../tools/check.sh",
        "mkdir out; cd out; sh ../tools/check.sh",
        "mkdir -p build/x && cd build/x && sh ../../tools/check.sh",
    ] {
        followed(command);
    }
}

#[test]
fn a_directory_a_circleci_script_creates_is_searched() {
    let config = "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
                  image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          \
                  - run:\n              name: Run tests\n              \
                  command: mkdir -p build && cd build && sh ../tools/check.sh\n";
    let hash = |script: &str| {
        job_hash(&[
            ("cigen.yml", config),
            (SCRIPT, script),
            ("src/lib.rs", "pub fn one() {}\n"),
        ])
    };
    assert_ne!(hash("echo checking\n"), hash("echo checking harder\n"));
}

#[test]
fn a_cd_inside_a_quoted_script_or_a_substitution_always_runs() {
    for command in [
        "bash -c 'cd tools && sh check.sh'",
        "sh -c \"cd tools; sh check.sh\"",
        "x=$(cd tools && sh check.sh) && echo $x",
        "echo $(cd tools && sh check.sh)",
    ] {
        always_runs_because(
            &fixture("", "", &quoted_step(command)),
            "a quoted command that changes directory",
        );
    }
}

#[test]
fn the_workspace_followed_by_what_cigen_cant_place_always_runs() {
    for (command, word) in [
        (
            r#"cd "$GITHUB_WORKSPACE/$D" && sh check.sh"#,
            // The grammar refuses it before the walker places the `cd`.
            "a path built from a variable",
        ),
        (
            r#"cd "$GITHUB_WORKSPACE"/too* && sh check.sh"#,
            "`<workspace>/too*`",
        ),
    ] {
        let repo = fixture("", "", &quoted_step(command));
        let warning = always_runs_warning(&repo).expect("a warning");
        assert!(warning.contains(word), "{warning}");
    }
    // An expression may expand to anything, so the strict grammar reads only the workspace.
    always_runs_because(
        &fixture(
            "",
            "",
            &quoted_step("cd ${{ github.workspace }}/${{ env.D }} && sh check.sh"),
        ),
        "an expression other than `github.workspace`",
    );
    // The common monorepo form: a step's working directory from a matrix value.
    let repo = fixture(
        "",
        "",
        "          - run:\n              name: Run tests\n              \
         command: sh check.sh\n              \
         working-directory: ${{ github.workspace }}/${{ matrix.package }}\n",
    );
    let warning = always_runs_warning(&repo).expect("a warning");
    assert!(
        warning.contains("`<workspace>/${{ matrix.package }}`"),
        "{warning}"
    );
}

#[test]
fn a_circleci_checkout_path_followed_by_a_variable_always_runs() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          \
         - run:\n              name: Run tests\n              command: cd ~/project/$D && sh check.sh\n",
    )
    .write(SCRIPT, "echo checking\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(support::REFUSED) && stderr.contains("a path built from a variable"),
        "{stderr}"
    );
}

/// A subshell, `popd` and `cd -` put the script back where it was, so a path after them is
/// placed from there: here, outside the project, so the job always runs.
#[test]
fn after_a_subshell_popd_or_cd_back_the_script_is_where_it_was() {
    for command in [
        "(cd tools && true); cd ../workspace/a && sh check.sh",
        "pushd tools && popd && cd ../workspace/a && sh check.sh",
        "cd tools && cd - && cd ../workspace/a && sh check.sh",
    ] {
        let repo = fixture("", "", &quoted_step(command));
        let warning = always_runs_warning(&repo).expect(command);
        assert!(warning.contains("`../workspace/a`"), "{command}: {warning}");
    }
    for command in [
        "(cd tools/sub && true); cd tools && sh check.sh",
        "pushd tools/sub && popd && cd tools && sh check.sh",
        "cd tools/sub && cd - && cd tools && sh check.sh",
        "pushd tools && pushd sub && popd && sh check.sh",
    ] {
        followed(command);
    }
}

#[test]
fn a_move_cigen_doesnt_follow_always_runs() {
    for (command, word) in [
        ("cd tools | cat; sh tools/check.sh", "a pipe beside a move"),
        ("popd; sh tools/check.sh", "`popd` with no `pushd`"),
        ("cd -; sh tools/check.sh", "`cd -` with no directory before"),
    ] {
        let repo = fixture("", "", &quoted_step(command));
        let warning = always_runs_warning(&repo).expect(command);
        let word = if word.starts_with('`') || !word.starts_with("cd") {
            word.to_string()
        } else {
            format!("`{word}`")
        };
        assert!(warning.contains(&word), "{command}: {warning}");
    }
}

/// On GitHub too, an absolute, home or runner temp path may lead back into the project.
#[test]
fn paths_outside_the_project_on_github_always_run() {
    for (command, word) in [
        (
            "cd $RUNNER_TEMP/../workspace/a && sh check.sh",
            "a path built from a variable",
        ),
        ("cd /tmp && sh check.sh", "`/tmp`"),
        ("cd ~ && sh check.sh", "`~`"),
    ] {
        let repo = fixture("", "", &quoted_step(command));
        let warning = always_runs_warning(&repo).expect(command);
        assert!(warning.contains(word), "{warning}");
    }
}

/// Under PowerShell or cmd a backslash separates paths: `tools\check.sh` is the script.
#[test]
fn windows_shells_keep_backslashes() {
    let hashes = |image: &str, extra: &str, step_shell: &str| {
        let config = format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
             image: {image}\n        inputs: ['src/**']\n{extra}        steps:\n          \
             - run:\n              name: Run tests\n{step_shell}              \
             command: 'sh tools\\check.sh'\n"
        );
        let hash = |script: &str| {
            job_hash(&[
                ("cigen.yml", &config),
                (SCRIPT, script),
                ("tools/sub/README.md", "below tools\n"),
                ("src/lib.rs", "pub fn one() {}\n"),
            ])
        };
        (hash("echo checking\n"), hash("echo checking harder\n"))
    };
    for (image, extra, step_shell) in [
        ("ubuntu-latest", "", "              shell: pwsh\n"),
        ("ubuntu-latest", "", "              shell: cmd\n"),
        (
            "ubuntu-latest",
            "        github:\n          defaults:\n            run:\n              shell: powershell\n",
            "",
        ),
        // A Windows runner's default shell is PowerShell.
        ("windows-latest", "", ""),
    ] {
        let (before, after) = hashes(image, extra, step_shell);
        assert_ne!(before, after, "{image} {extra}{step_shell}");
    }
}
