//! A script named in double quotes as a step's program (`"${{ github.action_path }}/x.sh"`,
//! `"./tools/x.sh"`) is read as the same word unquoted: an edit to it changes the job's hash
//! (#665). A quoted word holding anything but a literal path still never skips.

mod support;

use support::fixture_repo::FixtureRepo;

/// A repository whose job `test` runs `steps` (indented as a job's), with the local action `x`
/// (`action.yml` holding one step that runs `action_run`) and `files`.
fn repo(steps: &str, action_run: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n{steps}  - name: Run tests\n    \
                 run: echo testing\n"
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n");
    if !action_run.is_empty() {
        repo.write(
            ".github/actions/x/action.yml",
            &format!(
                "name: x\nruns:\n  using: composite\n  steps:\n    - run: {action_run}\n      \
                 shell: bash\n"
            ),
        );
    }
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("initial");
    repo
}

/// `cigen hash --job test`, or `None` when it fails or two runs differ (the job never skips).
fn hash(repo: &FixtureRepo) -> Option<String> {
    let once = || {
        let output = (support::cigen().current_dir(repo.path()))
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        output
            .status
            .success()
            .then(|| String::from_utf8(output.stdout).unwrap())
    };
    let first = once()?;
    (Some(&first) == once().as_ref()).then_some(first)
}

/// The job skips when nothing changes, and an edit to `script` changes its hash.
fn reads(repo: &FixtureRepo, script: &str, case: &str) {
    let before = hash(repo);
    assert!(
        before.is_some(),
        "{case}: the job should skip when nothing changes"
    );
    repo.write(script, "echo two\n");
    repo.commit("edit the script");
    let after = hash(repo);
    assert!(after.is_some(), "{case}");
    assert_ne!(before, after, "{case}");
}

const USES: &str = "  - uses: ./.github/actions/x\n";

#[test]
fn a_quoted_action_path_script_is_read() {
    for run in [
        r#"'"${{ github.action_path }}/x.sh"'"#,
        r#"'"${GITHUB_ACTION_PATH}/x.sh"'"#,
        r#"'"$GITHUB_ACTION_PATH/x.sh"'"#,
        r#"'"${{ github.action_path }}/x.sh" --flag'"#,
    ] {
        let files = [(".github/actions/x/x.sh", "echo one\n")];
        let repo = repo(USES, run, &files);
        reads(&repo, ".github/actions/x/x.sh", run);
    }
}

#[test]
fn a_quoted_project_script_is_read() {
    for run in [
        r#"'"./tools/x.sh"'"#,
        r#"'"tools/x.sh"'"#,
        "\"'./tools/x.sh'\"",
    ] {
        let steps = format!("  - run: {run}\n");
        let files = [("tools/x.sh", "echo one\n")];
        let repo = repo(&steps, "", &files);
        reads(&repo, "tools/x.sh", run);
    }
}

/// A quoted word holding a value cigen can't see still never skips.
#[test]
fn a_quoted_word_with_an_unseen_value_never_skips() {
    for run in [r#"'"$DIR/x.sh"'"#, r#"'"${{ env.DIR }}/x.sh"'"#] {
        let steps = format!("  - run: {run}\n");
        let files = [("tools/x.sh", "echo one\n")];
        let repo = repo(&steps, "", &files);
        assert!(hash(&repo).is_none(), "{run}");
    }
}
