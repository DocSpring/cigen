//! A job whose checkout keeps its hash from reading this commit's files (`cigen::checkout_options`)
//! never skips, in either mode: its `checkout:` or an `actions/checkout` step in its steps sets
//! `ref`, `sparse-checkout`, `path` and the like. `cigen explain` says so. One that sets
//! `submodules` hashes every submodule's pin instead, so it skips until a pin moves.

mod support;

use cigen_mockci::Outcome;
use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;
use support::plan_reasons::reason_of;
use support::planner::{fixture_with, run};
use support::skip::{TEST_STEP, push, simulator};

const MODES: [&str; 2] = ["planner", "in_job"];

/// The planner fixture with `test_extra` in `test`'s config, under `mode`.
fn fixture_in(mode: &str, test_extra: &str) -> (FixtureRepo, String) {
    let repo = fixture_with(test_extra, "");
    let config = std::fs::read_to_string(repo.path().join(".cigen/config.yml")).unwrap();
    let config = config.replace("skip: planner", &format!("skip: {mode}"));
    repo.write(".cigen/config.yml", &config).generate();
    (repo, config)
}

/// The review's case: a job checks out a fixed ref, and a later commit changes the job's step.
/// Its hash read the ref's files, not the commit's, so the new commit's run skipped a job that
/// now fails: under the planner, which checked out that ref too, and in the job's own skip flow.
/// A sparse checkout is the same: the hash missed `.cigen/`, which it leaves out. Such a job has
/// no skip flow and the planner leaves it out, so it runs (mockci's checkout honours `ref` and
/// `sparse-checkout`). The ref is a tag on the first commit; a branch such as `main` checked out
/// by a pull request's run is the same case.
#[test]
fn a_job_whose_checkout_moves_the_tree_runs_when_its_config_changes_in_both_modes() {
    for checkout in ["ref: stable", "sparse-checkout: tests"] {
        for mode in MODES {
            let (repo, config) =
                fixture_in(mode, &format!("        checkout:\n          {checkout}\n"));
            let mut sim = simulator(&repo);
            let sha = repo.commit("initial");
            repo.git_output(&["tag", "stable"]);
            let first = run(&mut sim, &push(&sha));
            assert_eq!(
                first.job("test").result,
                Outcome::Success,
                "{checkout} {mode}: {first}"
            );

            repo.write(
                ".cigen/config.yml",
                &config.replace("command: sh tests/test.sh", "command: exit 1"),
            )
            .generate();
            let sha = repo.commit("break the test job");
            let broken = run(&mut sim, &push(&sha));
            assert_eq!(
                broken.job("test").result,
                Outcome::Failure,
                "{checkout} {mode}: {broken}"
            );
        }
    }
}

/// An `actions/checkout` step in the job's own steps that sets `ref` checks out the ref's files,
/// so the job never skips: when the ref moves to a commit whose tests fail, a run on an unrelated
/// commit must run the job and fail, in both modes. Before, its hash read this commit's files,
/// which hadn't changed, so it skipped.
#[test]
fn a_checkout_step_with_a_ref_runs_the_job_when_the_ref_moves_in_both_modes() {
    for mode in MODES {
        let (repo, config) = fixture_in(mode, "");
        let config = config.replace(
            "          - run: { name: Run tests, command: sh tests/test.sh }",
            "          - uses: actions/checkout@v4\n            with: { ref: stable }\n          \
             - run: { name: Run tests, command: sh tests/test.sh }",
        );
        assert!(config.contains("ref: stable"), "{config}");
        repo.write(".cigen/config.yml", &config).generate();
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        repo.git_output(&["tag", "stable"]);
        let first = run(&mut sim, &push(&sha));
        assert_eq!(
            first.job("test").result,
            Outcome::Success,
            "{mode}: {first}"
        );

        // `stable` moves to a side branch's commit whose tests fail.
        let main = repo.git_output(&["rev-parse", "--abbrev-ref", "HEAD"]);
        let main = main.trim();
        repo.git_output(&["checkout", "-q", "-b", "side"]);
        repo.write("tests/test.sh", "echo broken\nexit 1\n");
        repo.commit("break the tests on a side branch");
        repo.git_output(&["tag", "-f", "stable"]);
        repo.git_output(&["checkout", "-q", main]);

        // An unrelated commit on main: none of the job's inputs change.
        repo.write("README.md", "unrelated\n");
        let sha = repo.commit("unrelated");
        let moved = run(&mut sim, &push(&sha));
        assert_eq!(
            moved.job("test").result,
            Outcome::Failure,
            "{mode}: {moved}"
        );
    }
}

/// `cigen plan` gives the checkout as the reason the job never skips, in both modes (in `in_job`,
/// where the job has no skip flow, as much as under the planner). GitHub resolves an action's name
/// whatever its case, so `Actions/Checkout` is read as `actions/checkout`.
#[test]
fn cigen_plan_names_a_checkout_step_that_moves_the_tree_in_both_modes() {
    // `Ref` too: GitHub matches inputs in any case (#668).
    for (uses, key) in [
        ("actions/checkout@v4", "ref"),
        ("Actions/Checkout@v4", "ref"),
        ("actions/checkout@v4", "Ref"),
    ] {
        for mode in MODES {
            let (repo, config) = fixture_in(mode, "");
            let config = config.replace(
                "          - run: { name: Run tests, command: sh tests/test.sh }",
                &format!(
                    "          - uses: {uses}\n            with: {{ {key}: stable }}\n          \
                     - run: {{ name: Run tests, command: sh tests/test.sh }}"
                ),
            );
            repo.write(".cigen/config.yml", &config).generate();
            let (_, reason) = reason_of(&repo, "test");
            assert!(
                reason.contains("sets `ref`"),
                "{uses} {key} {mode}: {reason}"
            );
        }
    }
}

/// `.gitmodules` for `vendor/lib`, fetched from `url`.
fn gitmodules(url: &str) -> String {
    format!("[submodule \"vendor/lib\"]\n\tpath = vendor/lib\n\turl = {url}\n")
}

/// Pins `vendor/lib` to `sha`, as a submodule left uninitialised: an empty directory and its
/// gitlink, and a `.gitmodules` entry when there's none. Without the directory, `commit`'s
/// `git add --all` would drop the gitlink.
fn pin(repo: &FixtureRepo, sha: &str) {
    std::fs::create_dir_all(repo.path().join("vendor/lib")).unwrap();
    if !repo.path().join(".gitmodules").exists() {
        repo.write(".gitmodules", &gitmodules("https://example.com/lib.git"));
    }
    repo.git_output(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("160000,{sha},vendor/lib"),
    ]);
}

/// Whether the job did its work: the planner gave it no runner, or its own skip flow skipped the
/// test step.
fn worked(run: &cigen_mockci::RunReport) -> bool {
    let job = run.job("test");
    job.result != Outcome::Skipped && job.ran(TEST_STEP)
}

/// `submodules: true` brings in a submodule's files, which its pin fixes: the job's hash reads
/// every submodule's pin (its gitlink), though no input names one. A commit that only moves the
/// pin runs the job, and one that changes nothing it reads skips it, in both modes.
#[test]
fn a_job_with_submodules_runs_when_only_a_submodules_pin_moves() {
    for mode in MODES {
        let (repo, _) = fixture_in(mode, "        checkout:\n          submodules: true\n");
        pin(&repo, "1111111111111111111111111111111111111111");
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial, with a submodule");
        let first = run(&mut sim, &push(&sha));
        assert!(first.job("test").ran(TEST_STEP), "{mode}: {first}");

        repo.write("README.md", "unrelated\n");
        let sha = repo.commit("change nothing the job reads");
        let same = run(&mut sim, &push(&sha));
        assert!(!worked(&same), "{mode}: {same}");

        pin(&repo, "2222222222222222222222222222222222222222");
        let sha = repo.commit("move the submodule's pin");
        let moved = run(&mut sim, &push(&sha));
        assert!(worked(&moved), "{mode}: {moved}");

        // A new url can fail the checkout at the same pin (#719 review).
        repo.write(".gitmodules", &gitmodules("git@example.com:lib.git"));
        let sha = repo.commit("fetch the submodule from somewhere else");
        let moved = run(&mut sim, &push(&sha));
        assert!(worked(&moved), "{mode}: {moved}");
    }
}

/// A local composite action the job uses that checks out submodules counts the pins too (#721):
/// an `actions/checkout` step with `submodules` among its steps, or a `git submodule` command
/// there (refused unless a trust covers it, as in the job's own steps). The job needs no other
/// job, so only its own hash decides.
#[test]
fn a_local_action_that_checks_out_submodules_runs_when_only_a_pin_moves() {
    let checkout = "    - uses: actions/checkout@v4\n      with: { submodules: true }\n";
    for mode in MODES {
        let repo = with_local_action(mode, checkout, "");
        pin(&repo, "1111111111111111111111111111111111111111");
        let sha = repo.commit("initial, with a submodule");
        let mut sim = simulator(&repo);
        let first = run(&mut sim, &push(&sha));
        assert!(first.job("test").ran(TEST_STEP), "{mode}: {first}");

        repo.write("README.md", "unrelated\n");
        let sha = repo.commit("change nothing the job reads");
        let same = run(&mut sim, &push(&sha));
        assert!(!worked(&same), "{mode}: nothing it reads changed\n{same}");

        pin(&repo, "2222222222222222222222222222222222222222");
        let sha = repo.commit("move the submodule's pin");
        let moved = run(&mut sim, &push(&sha));
        assert!(
            worked(&moved),
            "{mode}: only the pin moved, so the job must run\n{moved}"
        );
    }
    // mockci can't fetch the submodule, so a `git submodule` command is checked by what the hash
    // reads.
    let pinned = ("vendor/lib".to_string(), "submodule pin".to_string());
    for (step, trust) in [
        (checkout, ""),
        (
            "    - shell: bash\n      run: git submodule update --init\n",
            "      trust_inputs: the pins are hashed\n",
        ),
        // In an action the action uses.
        ("    - uses: ./.github/actions/inner\n", ""),
    ] {
        let repo = with_local_action("in_job", step, trust);
        pin(&repo, "1111111111111111111111111111111111111111");
        repo.commit("initial, with a submodule");
        let files = derived_files(&repo, "test");
        assert!(files.contains(&pinned), "{step}: {files:?}");
    }
}

/// A repository whose one job, `test`, uses the local composite action `fetch` with the steps
/// `steps`, then runs its tests, under `mode`. `trust` is added to the `uses:` step.
fn with_local_action(mode: &str, steps: &str, trust: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    // Another local action, for `fetch` to use in turn.
    repo.write(
        ".github/actions/inner/action.yml",
        "name: inner\nruns:\n  using: composite\n  steps:\n    - uses: actions/checkout@v4\n      with: { submodules: recursive }\n",
    );
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: {mode}\n    jobs:\n      test:\n        \
             image: ubuntu-latest\n        inputs: ['tests/**']\n        steps:\n          \
             - uses: ./.github/actions/fetch\n{trust_lines}          \
             - run: {{ name: Run tests, command: sh tests/test.sh }}\n",
            trust_lines = trust.lines().map(|line| format!("      {line}\n")).collect::<String>()
        ),
    )
    .write(
        ".github/actions/fetch/action.yml",
        &format!("name: fetch\nruns:\n  using: composite\n  steps:\n{steps}"),
    )
    .write("tests/test.sh", "echo testing\n")
    .generate();
    repo
}

/// The derived files `cigen explain` gives `job`, as `(path, reason)`.
fn derived_files(repo: &FixtureRepo, job: &str) -> Vec<(String, String)> {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", job, "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let explained: Json = serde_json::from_slice(&output.stdout).unwrap();
    let files = explained["derived"]["files"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    (files.iter())
        .map(|file| {
            let text = |key: &str| file[key].as_str().unwrap_or_default().to_string();
            (text("path"), text("reason"))
        })
        .collect()
}

/// The pin is hashed because of the checkout, whatever else the job reads: `explain` lists it
/// as a `submodule pin` for a job whose checkout sets `submodules`, and not for one that doesn't.
#[test]
fn explain_lists_each_pin_of_a_job_with_submodules() {
    let pinned = ("vendor/lib".to_string(), "submodule pin".to_string());
    for (extra, listed) in [
        ("        checkout:\n          submodules: recursive\n", true),
        ("        checkout:\n          submodules: false\n", false),
        ("", false),
    ] {
        let (repo, _) = fixture_in("in_job", extra);
        pin(&repo, "1111111111111111111111111111111111111111");
        repo.commit("initial, with a submodule");
        let files = derived_files(&repo, "test");
        assert_eq!(files.contains(&pinned), listed, "{extra}: {files:?}");
        let settings = (".gitmodules".to_string(), "submodule settings".to_string());
        assert_eq!(files.contains(&settings), listed, "{extra}: {files:?}");
    }
}

/// A checkout step that sets `submodules`, in the job's steps or in a command it uses, counts
/// the pins too, and so does a `git submodule` command.
#[test]
fn explain_lists_the_pins_of_a_checkout_step_with_submodules() {
    let pinned = ("vendor/lib".to_string(), "submodule pin".to_string());
    let run = "          - run: { name: Run tests, command: sh tests/test.sh }";
    let in_steps =
        "          - uses: actions/checkout@v4\n            with: { Submodules: true }\n";
    let command = "commands:\n  fetch:\n    steps:\n      - uses: actions/checkout@v4\n        \
                   with: { Submodules: true }\n";
    // Refused, as a write cigen can't name, unless a trust covers it (#719 review).
    let update = "          - run: git submodule update --init --recursive\n            \
                  trust_inputs: the pins are hashed\n";
    for (in_command, how) in [(false, "step"), (true, "step"), (false, "git")] {
        let (repo, config) = fixture_in("in_job", "");
        let config = match (in_command, how) {
            (_, "git") => config.replace(run, &format!("{update}{run}")),
            (false, _) => config.replace(run, &format!("{in_steps}{run}")),
            (true, _) => config.replace(run, &format!("          - fetch\n{run}")) + command,
        };
        repo.write(".cigen/config.yml", &config).generate();
        pin(&repo, "1111111111111111111111111111111111111111");
        repo.commit("initial, with a submodule");
        let files = derived_files(&repo, "test");
        assert!(
            files.contains(&pinned),
            "{how} in a command: {in_command}: {files:?}"
        );
    }
}

/// `cigen explain` says a job whose checkout moves the tree never skips, and why.
#[test]
fn explain_says_such_a_job_never_skips() {
    let (repo, _) = fixture_in("in_job", "        checkout:\n          path: app\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let explained: Json = serde_json::from_slice(&output.stdout).unwrap();
    let reason = explained["always_runs"].as_str().unwrap_or_default();
    assert!(reason.contains("`path`"), "{explained}");

    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("It never skips: its checkout sets `path`"),
        "{text}"
    );
}
