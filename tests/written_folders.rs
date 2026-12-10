//! #621, end to end: a step downloads into a folder under `$RUNNER_TEMP`, and a later step hands
//! that folder to a project script, which may run what's in it. The job always runs.

mod support;

use support::fixture_repo::FixtureRepo;

/// The job always runs, whatever refuses it.
const RUNS: &str = "this hash is used once";

fn explained(second: &str) -> String {
    explained_after(
        "curl -fsSL -o \"$RUNNER_TEMP/dl/x.sh\" https://example.com/x.sh",
        &format!("run: '{second}'"),
    )
}

/// `cigen explain test` for a job whose first step runs `first` and whose second is `second`, a
/// step's YAML (`run: …` or `uses: ./.github/actions/check`, which runs `action`'s command).
fn explained_after(first: &str, second: &str) -> String {
    explained_with(first, second, "true")
}

fn explained_with(first: &str, second: &str, action: &str) -> String {
    explained_on("rust:latest", first, second, action)
}

/// [`explained_with`] for a job on `image` (`macos-latest`, a runner).
fn explained_on(image: &str, first: &str, second: &str, action: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: {image}\n        \
             inputs: ['src/**']\n        steps:\n          - run: '{first}'\n          - {second}\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("tools/check.sh", "for f in \"$1\"/*.sh; do sh \"$f\"; done\n")
    .write(
        ".github/actions/check/action.yml",
        &format!("name: check\nruns:\n  using: composite\n  steps:\n    - run: {action}\n      shell: bash\n"),
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_later_step_given_the_folder_a_download_filled_always_runs() {
    for second in [
        "tools/check.sh \"$RUNNER_TEMP/dl\"",
        "tools/check.sh \"${RUNNER_TEMP}/dl\"",
        "tools/check.sh \"$RUNNER_TEMP/dl/x.sh\"",
        "tools/check.sh \"$RUNNER_TEMP/dl/\"",
    ] {
        assert!(explained(second).contains(RUNS), "{second}");
    }
    // A known place the download didn't fill is read (#618), and so is a neighbour's name.
    for second in [
        "tools/check.sh \"$RUNNER_TEMP/other\"",
        "tools/check.sh \"$RUNNER_TEMP/dl2\"",
    ] {
        assert!(!explained(second).contains(RUNS), "{second}");
    }
}

#[test]
fn other_spellings_of_the_folder_and_the_root_always_run() {
    // #635's review: `//`, `.` parts, attached short options, an `@` file, and the root itself.
    for second in [
        "tools/check.sh \"$RUNNER_TEMP//dl\"",
        "tools/check.sh \"$RUNNER_TEMP/./dl\"",
        "tools/check.sh -d\"$RUNNER_TEMP/dl\"",
        "tools/check.sh @\"$RUNNER_TEMP/dl/args\"",
        "tools/check.sh \"$RUNNER_TEMP\"",
        "tools/check.sh \"$RUNNER_TEMP/\"",
    ] {
        assert!(explained(second).contains(RUNS), "{second}");
    }
    let first = "curl -fsSL -o /tmp/./dl/x.sh https://example.com/x.sh";
    for second in [
        "tools/check.sh //tmp/dl",
        "tools/check.sh -C/tmp/dl",
        "tools/check.sh /tmp",
    ] {
        assert!(
            explained_after(first, &format!("run: '{second}'")).contains(RUNS),
            "{second}"
        );
    }
    assert!(!explained_after(first, "run: 'tools/check.sh /tmp/other'").contains(RUNS));
}

#[test]
fn a_local_action_given_the_folder_always_runs() {
    let first = "curl -fsSL -o \"$RUNNER_TEMP/dl/x.sh\" https://example.com/x.sh";
    let uses = "uses: ./.github/actions/check";
    for action in [
        "tools/check.sh \"$RUNNER_TEMP/dl\"",
        "tools/check.sh /tmp/dl/sub",
    ] {
        let first = if action.contains("/tmp/") {
            "curl -fsSL -o /tmp/dl/x.sh https://example.com/x.sh"
        } else {
            first
        };
        assert!(
            explained_with(first, uses, &format!("'{action}'")).contains(RUNS),
            "{action}"
        );
    }
    assert!(!explained_with(first, uses, "'tools/check.sh \"$RUNNER_TEMP/other\"'").contains(RUNS));
}

#[test]
fn a_climb_back_into_the_folder_always_runs() {
    // #635's second review: `..` may climb back into the folder, or follow a link.
    let first = "curl -fsSL -o /tmp/dl/x.sh https://example.com/x.sh";
    for second in [
        "tools/check.sh /tmp/x/../dl",
        "tools/check.sh /tmp/../tmp/dl",
    ] {
        let run = format!("run: '{second}'");
        assert!(explained_after(first, &run).contains(RUNS), "{second}");
        let action = format!("'{second}'");
        let uses = "uses: ./.github/actions/check";
        assert!(
            explained_with(first, uses, &action).contains(RUNS),
            "{second}"
        );
    }
    assert!(!explained_after(first, "run: 'tools/check.sh /tmp/other'").contains(RUNS));
}

#[test]
fn a_macos_spelling_of_the_folder_always_runs() {
    // #635's second review: a macOS runner's file system ignores case, and `/tmp` is
    // `/private/tmp` there.
    let first = "curl -fsSL -o /tmp/dl/x.sh https://example.com/x.sh";
    for second in [
        "tools/check.sh /tmp/DL",
        "tools/check.sh /TMP/dl",
        "tools/check.sh /private/tmp/dl",
    ] {
        let run = format!("run: '{second}'");
        assert!(
            explained_on("macos-latest", first, &run, "true").contains(RUNS),
            "{second}"
        );
    }
    let other = "run: 'tools/check.sh /private/tmp/other'";
    assert!(!explained_on("macos-latest", first, other, "true").contains(RUNS));
}

#[test]
fn an_expression_naming_the_folder_in_a_local_action_always_runs() {
    // #635's second review: `${{ runner.temp }}` in a composite action's `run:`.
    let first = "curl -fsSL -o \"$RUNNER_TEMP/dl/x.sh\" https://example.com/x.sh";
    let uses = "uses: ./.github/actions/check";
    for action in [
        "tools/check.sh ${{ runner.temp }}/dl",
        "tools/check.sh \"${{ runner.temp }}/dl\"",
        "tools/check.sh \"${{ runner.temp }}\"/dl",
        "tools/check.sh ${{ runner.temp }}",
        "tools/check.sh ${{ env.RUNNER_TEMP }}/dl",
    ] {
        let action = format!("'{action}'");
        assert!(
            explained_with(first, uses, &action).contains(RUNS),
            "{action}"
        );
    }
    let other = "'tools/check.sh ${{ runner.temp }}/other'";
    assert!(!explained_with(first, uses, other).contains(RUNS));
}

#[test]
fn a_project_folder_a_download_filled_always_runs() {
    // #635's second review: the same rule in the project, whose root is a folder too.
    let first = "curl -fsSL -o dl/x.sh https://example.com/x.sh";
    for second in [
        "tools/check.sh dl",
        "tools/check.sh ./dl/",
        "tools/check.sh \"$GITHUB_WORKSPACE/dl\"",
        "tools/check.sh .",
        "tools/check.sh \"$GITHUB_WORKSPACE/\"",
    ] {
        let run = format!("run: '{second}'");
        assert!(explained_after(first, &run).contains(RUNS), "{second}");
    }
    let uses = "uses: ./.github/actions/check";
    for action in [
        "tools/check.sh ${{ github.workspace }}/dl",
        "tools/check.sh ${{ github.workspace }}/",
        "tools/check.sh dl",
    ] {
        let action = format!("'{action}'");
        assert!(
            explained_with(first, uses, &action).contains(RUNS),
            "{action}"
        );
    }
    let workspace = "curl -fsSL -o \"$GITHUB_WORKSPACE/dl/x.sh\" https://example.com/x.sh";
    assert!(explained_after(workspace, "run: 'tools/check.sh dl'").contains(RUNS));
    // A file directly in the project: its root.
    let root = "curl -fsSL -o x.sh https://example.com/x.sh";
    for second in ["tools/check.sh .", "tools/check.sh \"$GITHUB_WORKSPACE\""] {
        let run = format!("run: '{second}'");
        assert!(explained_after(root, &run).contains(RUNS), "{second}");
    }
    // Another folder, or a project file in a filled folder, still reads; so does the root after
    // a copy of a project file, whose content the hash covers (#635's fourth review).
    for second in ["tools/check.sh other", "tools/check.sh src"] {
        let run = format!("run: '{second}'");
        assert!(!explained_after(first, &run).contains(RUNS), "{second}");
    }
    let copy = "cp src/lib.rs dl/lib.rs";
    assert!(!explained_after(copy, "run: 'tools/check.sh .'").contains(RUNS));
}
