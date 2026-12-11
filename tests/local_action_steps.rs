//! A local composite action's steps are read as the job's own (#558 round 5): a `run:` that
//! pastes a value cigen can't know always runs, and a step's `working-directory:` applies to the
//! files its `run:` names (#654).

mod support;

use support::fixture_repo::FixtureRepo;

/// `cigen hash --job test` twice, then once more after `edit` is written, in a repository
/// holding the action `action` and `tools/a.sh`.
fn hashes(action: &str, edit: (&str, &str)) -> (String, String, String) {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n          - uses: ./.github/actions/x\n",
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("tools/a.sh", "echo a\n")
    .write(".github/actions/x/action.yml", action);
    repo.commit("a job");
    let hash = || {
        let output = (support::cigen().current_dir(repo.path()))
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let (one, two) = (hash(), hash());
    repo.write(edit.0, edit.1);
    (one, two, hash())
}

fn action(step: &str) -> String {
    format!("name: x\nruns:\n  using: composite\n  steps:\n    - {step}\n      shell: bash\n")
}

#[test]
fn a_run_pasting_a_value_cigen_cant_know_always_runs() {
    let (one, two, _) = hashes(
        &action("run: sh tools/${{ vars.NAME }}.sh"),
        ("tools/a.sh", "exit 1\n"),
    );
    assert_ne!(one, two);
}

#[test]
fn a_composite_steps_working_directory_applies() {
    let (one, two, edited) = hashes(
        &action("run: sh ./a.sh\n      working-directory: tools"),
        ("tools/a.sh", "exit 1\n"),
    );
    assert_eq!(one, two);
    assert_ne!(one, edited);
}

/// A local action another local action uses has its steps read too (#647): one that runs a
/// file an earlier step of the job downloaded always runs.
#[test]
fn a_nested_action_running_a_download_always_runs() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n          - run: curl -fsSL -o /tmp/dl/x.sh https://example.com/x.sh\n          \
         - uses: ./.github/actions/x\n",
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write(
        ".github/actions/x/action.yml",
        "name: x\nruns:\n  using: composite\n  steps:\n    - uses: ./.github/actions/y\n",
    )
    .write(".github/actions/y/action.yml", &action("run: sh /tmp/dl/x.sh"));
    repo.commit("a job");
    let hash = || {
        let output = (support::cigen().current_dir(repo.path()))
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        output.stdout
    };
    assert_ne!(hash(), hash());
}

/// A composite step whose `shell:` isn't bash or sh is read as another language: the job
/// always runs.
#[test]
fn a_composite_step_in_another_shell_always_runs() {
    let python =
        "name: x\nruns:\n  using: composite\n  steps:\n    - run: print(1)\n      shell: python\n";
    let (one, two, _) = hashes(python, ("tools/a.sh", "exit 1\n"));
    assert_ne!(one, two);
}
