//! The review of #419: routes by which a local action reaches a file through its action path
//! that the first version placed and then left out of the hash. Each case edits the file the job
//! really runs or reads, and the job must run again: either the file is hashed, or the action is
//! unhashable and the job runs every time.

mod support;

use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: [\"src/**\"]\n        steps:\n";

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

/// A job whose step uses `./.github/actions/check` with `calling` lines under it, the action
/// `files` (path under `.github/actions/`, or from the root after a `/`, and text) and a shared
/// script beside it; after an edit to `edited` (the same way), the job's hash must change.
fn reruns(label: &str, calling: &str, files: &[(&str, &str)], edited: &str) {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!("{CONFIG}          - uses: ./.github/actions/check\n{calling}"),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write(".github/actions/shared/s.sh", "echo shared\n");
    for (path, text) in files {
        repo.write(&placed(path), text);
    }
    repo.commit("initial");
    let before = hash_in(&repo);
    repo.write(&placed(edited), "echo changed\n");
    repo.commit("edit");
    assert_ne!(
        before,
        hash_in(&repo),
        "{label}: an edit to {edited} must make the job run"
    );
}

/// `path` under `.github/actions/`, or from the root when it starts with `/`.
fn placed(path: &str) -> String {
    match path.strip_prefix('/') {
        Some(root) => root.to_string(),
        None => format!(".github/actions/{path}"),
    }
}

/// A composite action with `steps` (YAML list items), and `inputs` above them.
fn action(inputs: &str, steps: &str) -> String {
    format!("{inputs}runs:\n  using: composite\n  steps:\n{steps}")
}

const INPUT: &str = "inputs:\n  cmd: {required: true}\n";

/// MUST 1: after a placed `cd`, a variable or a pasted `${{ env.X }}` holding a path.
#[test]
fn an_expansion_after_a_placed_cd_runs() {
    let steps = "    - run: cd \"$GITHUB_ACTION_PATH\" && sh \"$S\"\n      shell: bash\n      env:\n        S: ${{ inputs.cmd }}\n";
    reruns(
        "a variable from an input",
        "            with:\n              cmd: ../shared/s.sh\n",
        &[("check/action.yml", &action(INPUT, steps))],
        "shared/s.sh",
    );
    let steps = "    - run: cd \"$GITHUB_ACTION_PATH\" && ${{ env.CMD }}\n      shell: bash\n      env:\n        CMD: ${{ inputs.cmd }}\n";
    reruns(
        "a pasted env expression",
        "            with:\n              cmd: sh ../shared/s.sh\n",
        &[("check/action.yml", &action(INPUT, steps))],
        "shared/s.sh",
    );
    // With no cd, `${{ env.X }}` still pastes the input as code.
    let steps = "    - run: sh $GITHUB_ACTION_PATH/run.sh; ${{ env.CMD }}\n      shell: bash\n      env:\n        CMD: ${{ inputs.cmd }}\n";
    reruns(
        "a pasted env expression beside a placed file",
        "            with:\n              cmd: cd .github/actions/check && sh ../shared/s.sh\n",
        &[
            ("check/action.yml", &action(INPUT, steps)),
            ("check/run.sh", "echo run\n"),
        ],
        "shared/s.sh",
    );
}

/// MUST 2: a file reached outside the action is checked as the action's own files are.
#[test]
fn a_reached_file_is_checked_like_the_actions_own() {
    let lib = ("shared/s.sh", ". \"$(dirname \"$0\")/lib.sh\"\n");
    for run in [
        "sh \"$GITHUB_ACTION_PATH/../shared/s.sh\"",
        "cd \"$GITHUB_ACTION_PATH\" && sh ../shared/s.sh",
    ] {
        let steps = format!("    - run: {run}\n      shell: bash\n");
        reruns(
            run,
            "",
            &[
                ("check/action.yml", &action("", &steps)),
                lib,
                ("shared/lib.sh", "echo lib\n"),
            ],
            "shared/lib.sh",
        );
    }
    let steps =
        "    - run: cd \"$GITHUB_ACTION_PATH\" && python3 ../shared/main.py\n      shell: bash\n";
    reruns(
        "a Python file after a placed cd",
        "",
        &[
            ("check/action.yml", &action("", steps)),
            ("shared/main.py", "import helper\n"),
            ("shared/helper.py", "print(1)\n"),
        ],
        "shared/helper.py",
    );
}

/// MUST 3: after a placed `cd`, a `..` to a directory is never blanked.
#[test]
fn a_parent_directory_after_a_placed_cd_runs() {
    let steps = "    - run: cd \"$GITHUB_ACTION_PATH\" && make -C ../shared\n      shell: bash\n";
    reruns(
        "make -C ../shared",
        "",
        &[
            ("check/action.yml", &action("", steps)),
            ("shared/Makefile", "all:\n\tsh s.sh\n"),
        ],
        "shared/Makefile",
    );
}

/// MUST 4: a placed `cd` doesn't carry the directory on, through `$( )`, `$PWD` or `pwd`.
#[test]
fn the_directory_a_cd_reaches_doesnt_leak() {
    for run in [
        "D=$(cd \"$GITHUB_ACTION_PATH\" && pwd); sh \"${D::-5}shared/s.sh\"",
        "D=$(cd \"$GITHUB_ACTION_PATH\" && pwd); sh \"${D/check/shared}/s.sh\"",
        "cd \"$GITHUB_ACTION_PATH\" && sh \"$PWD/../shared/s.sh\"",
    ] {
        let steps = format!("    - run: {run}\n      shell: bash\n");
        reruns(
            run,
            "",
            &[("check/action.yml", &action("", &steps))],
            "shared/s.sh",
        );
    }
    // The directory written to `$GITHUB_ENV`, for a second action to climb from.
    let steps = "    - run: cd \"$GITHUB_ACTION_PATH\" && echo \"AP=$PWD\" >> \"$GITHUB_ENV\"\n      shell: bash\n";
    let second = "    - run: sh \"$AP/../shared/s.sh\"\n      shell: bash\n";
    reruns(
        "the directory in GITHUB_ENV",
        "          - uses: ./.github/actions/second\n",
        &[
            ("check/action.yml", &action("", steps)),
            ("second/action.yml", &action("", second)),
        ],
        "shared/s.sh",
    );
    // A script the action runs after the cd, which finds the directory with `pwd`.
    let steps = "    - run: cd \"$GITHUB_ACTION_PATH\" && sh run.sh\n      shell: bash\n";
    reruns(
        "pwd in a script run after the cd",
        "",
        &[
            ("check/action.yml", &action("", steps)),
            ("check/run.sh", "D=$(pwd)\nsh \"${D/check/shared}/s.sh\"\n"),
        ],
        "shared/s.sh",
    );
}

/// A non-breaking space after a placed `cd` is no literal word: the job runs, and nothing panics.
#[test]
fn a_wide_separator_after_a_placed_cd_runs() {
    let steps =
        "    - run: cd \"$GITHUB_ACTION_PATH\" && echo\u{a0}../shared/s.sh\n      shell: bash\n";
    reruns(
        "NBSP",
        "",
        &[("check/action.yml", &action("", steps))],
        "shared/s.sh",
    );
}

/// A value passed to a local action that names the action path, which the action pastes as code.
#[test]
fn the_action_path_passed_in_with_runs() {
    let steps = "    - run: ${{ inputs.cmd }}\n      shell: bash\n";
    reruns(
        "with: naming the action path",
        "            with:\n              cmd: sh $GITHUB_ACTION_PATH/../shared/s.sh\n",
        &[("check/action.yml", &action(INPUT, steps))],
        "shared/s.sh",
    );
}

/// Round 2 of the review: a `cd` to the action path is never placed, since what runs after it
/// can build a path from the action's directory at run time.
#[test]
fn a_cd_to_the_action_path_runs() {
    let cd = "    - run: cd \"$GITHUB_ACTION_PATH\" && sh run.sh\n      shell: bash\n";
    reruns(
        "a path built in a script after the cd",
        "",
        &[
            ("check/action.yml", &action("", cd)),
            ("check/run.sh", "D=.\nsh \"$D$D/shared/s.sh\"\n"),
        ],
        "shared/s.sh",
    );
    for run in [
        "cd \"$GITHUB_ACTION_PATH\" && make -C../shared",
        "cd \"$GITHUB_ACTION_PATH\" && sh /proc/self/cwd/../shared/s.sh",
    ] {
        let steps = format!("    - run: {run}\n      shell: bash\n");
        let files = [
            ("check/action.yml", action("", &steps)),
            ("shared/Makefile", "all:\n\tsh s.sh\n".to_string()),
        ];
        let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
        reruns(run, "", &files, "shared/s.sh");
    }
}

/// Round 2 of the review: an input in a step's `env:` may not set a variable that changes what
/// runs or where it looks.
#[test]
fn an_input_that_sets_path_or_bash_env_runs() {
    let input = "inputs:\n  value: {required: true}\n";
    let path = "    - run: sh \"$GITHUB_ACTION_PATH/run.sh\"\n      shell: bash\n      env:\n        PATH: ${{ inputs.value }}:/usr/bin:/bin\n";
    reruns(
        "PATH from an input",
        "            with:\n              value: tools/bin\n",
        &[
            ("check/action.yml", &action(input, path)),
            ("check/run.sh", "echo run\n"),
            ("/tools/bin/sh", "#!/bin/dash\nexec /bin/dash \"$@\"\n"),
        ],
        "/tools/bin/sh",
    );
    let bash_env = "    - run: sh \"$GITHUB_ACTION_PATH/run.sh\"\n      shell: bash\n      env:\n        BASH_ENV: ${{ inputs.value }}/env.sh\n";
    reruns(
        "BASH_ENV from an input",
        "            with:\n              value: tools\n",
        &[
            ("check/action.yml", &action(input, bash_env)),
            ("check/run.sh", "echo run\n"),
            ("/tools/env.sh", "echo env\n"),
        ],
        "/tools/env.sh",
    );
}
