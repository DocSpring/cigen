//! A job's `checkout:` options and the GitHub planner (`skip: planner`). The planner hashes the
//! files its own checkout gives, so it can plan a job only when the job's checkout gives the same
//! files at the same commit: options that leave the files alone never stop it, `lfs`,
//! `submodules` and `filter` need every planned job to agree (and then the planner checks out
//! with them too), everything else (`ref`, `sparse-checkout`, history, `path`, …) leaves the job
//! out, and when nothing can be planned, `cigen generate` and `cigen validate` say why.

mod support;

use cigen_mockci::Outcome;
use serde_json::Value as Json;
use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;
use support::planner::{PLANNED, change, fixture_with, green, ran, run};
use support::skip::{push, simulator};

/// `cigen plan --format json`'s reason for each job of workflow `ci`.
fn reasons(repo: &FixtureRepo) -> Vec<(String, String, String)> {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["plan", "--format", "json", "--workflow", "ci"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let plan: Json = serde_json::from_slice(&output.stdout).unwrap();
    plan["workflows"][0]["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| {
            let text = |key: &str| job[key].as_str().unwrap_or_default().to_string();
            (text("id"), text("verdict"), text("reason"))
        })
        .collect()
}

fn reason_of(repo: &FixtureRepo, id: &str) -> (String, String) {
    reasons(repo)
        .into_iter()
        .find(|(job, _, _)| job == id)
        .map(|(_, verdict, reason)| (verdict, reason))
        .unwrap_or_else(|| panic!("no job `{id}` in the plan"))
}

/// The `with:` of the planner job's checkout step, or `None` if it has none.
fn planner_checkout(repo: &FixtureRepo) -> Option<Value> {
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: Value = serde_yaml::from_str(&text).unwrap();
    let steps = workflow["jobs"]["cigen_plan"]["steps"]
        .as_sequence()
        .unwrap();
    let checkout = steps
        .iter()
        .find(|step| {
            step["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with("actions/checkout@"))
        })
        .expect("the planner checks out the repository");
    checkout.get("with").cloned()
}

#[test]
fn options_that_leave_the_files_alone_keep_a_job_planned() {
    let repo = fixture_with(
        "        checkout:\n          fetch-depth: 1\n          persist-credentials: false\n          clean: true\n",
        "",
    );
    assert_eq!(
        reason_of(&repo, "test").0,
        "looks_up",
        "{:?}",
        reasons(&repo)
    );
    assert_eq!(planner_checkout(&repo), None);

    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = run(&mut sim, &push(&sha));
    green(&first);
    assert_eq!(ran(&first), PLANNED, "{first}");
    let second = run(&mut sim, &push(&sha));
    green(&second);
    assert!(ran(&second).is_empty(), "{second}");

    // Planned, it still runs when its inputs change.
    let sha = change(&repo, "tests/test.sh", "echo testing again\n");
    let changed = run(&mut sim, &push(&sha));
    green(&changed);
    assert_eq!(ran(&changed), ["build", "test"], "{changed}");
}

#[test]
fn a_job_whose_options_change_the_files_is_left_out_when_the_others_check_out_differently() {
    let repo = fixture_with("        checkout:\n          lfs: true\n", "");
    let (verdict, reason) = reason_of(&repo, "test");
    assert_eq!(verdict, "runs");
    assert!(
        reason.contains("other planned jobs check out differently"),
        "{reason}"
    );
    // `build` is planned, but runs whenever `test` does, which needs it.
    let (verdict, reason) = reason_of(&repo, "build");
    assert!(!reason.contains("checkout"), "{verdict}: {reason}");
    assert_eq!(reason_of(&repo, "docs").0, "looks_up");
    assert_eq!(
        planner_checkout(&repo),
        None,
        "the planner checks out as `build` and `docs` do"
    );
}

/// The planner fixture's three jobs, every one checking out with `checkout` (config text,
/// indented as a job's keys).
fn every_job_checks_out_with(checkout: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             build:\n        image: rust:latest\n        inputs: ['src/**', 'Cargo.toml']\n{checkout}        \
             steps:\n          - run: {{ name: Build, command: sh src/build.sh }}\n      \
             test:\n        image: rust:latest\n        needs: [build]\n        \
             inputs: ['src/**', 'tests/**']\n{checkout}        \
             steps:\n          - run: {{ name: Run tests, command: sh tests/test.sh }}\n      \
             docs:\n        image: rust:latest\n        inputs: ['docs/**']\n{checkout}        \
             steps:\n          - run: {{ name: Build docs, command: sh docs/build.sh }}\n"
        ),
    )
    .write("src/build.sh", "echo building\n")
    .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
    .write("tests/test.sh", "echo testing\n")
    .write("docs/build.sh", "echo docs\n")
    .generate();
    repo
}

#[test]
fn when_every_planned_job_agrees_the_planner_checks_out_with_their_options() {
    let repo = every_job_checks_out_with(
        "        checkout:\n          lfs: true\n          submodules: recursive\n          \
         fetch-depth: 1\n",
    );
    for job in PLANNED {
        assert_eq!(reason_of(&repo, job).0, "looks_up", "{:?}", reasons(&repo));
    }
    // `lfs` and `submodules` change the files, so the planner shares them; `fetch-depth`
    // doesn't, so it doesn't.
    let with = planner_checkout(&repo).expect("the planner checks out with the shared options");
    assert_eq!(
        serde_yaml::to_string(&with).unwrap(),
        "lfs: true\nsubmodules: recursive\n"
    );

    // Planned, each still runs when its inputs change.
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = run(&mut sim, &push(&sha));
    green(&first);
    assert_eq!(ran(&first), PLANNED, "{first}");
    let second = run(&mut sim, &push(&sha));
    green(&second);
    assert!(ran(&second).is_empty(), "{second}");
    let sha = change(&repo, "tests/test.sh", "echo testing again\n");
    let changed = run(&mut sim, &push(&sha));
    green(&changed);
    assert_eq!(ran(&changed), ["build", "test"], "{changed}");
    let sha = change(&repo, "docs/build.sh", "echo docs again\n");
    let changed = run(&mut sim, &push(&sha));
    green(&changed);
    assert_eq!(ran(&changed), ["docs"], "{changed}");
}

#[test]
fn options_that_change_the_commit_tree_or_history_leave_a_job_out() {
    let cases = [
        ("ref: main", "sets `ref`"),
        (
            "ref: ${{ github.event.pull_request.head.sha }}",
            "sets `ref`",
        ),
        ("sparse-checkout: src", "sets `sparse-checkout`"),
        ("sparse-checkout-cone-mode: false", "sets `sparse-checkout`"),
        ("fetch-depth: 0", "fetches history or tags"),
        ("fetch-tags: true", "fetches history or tags"),
        ("clean: false", "sets `clean: false`"),
        (
            "github-server-url: https://git.example.com",
            "`github-server-url`",
        ),
        ("lfs: ${{ env.LFS }}", "from an expression"),
    ];
    for (option, expected) in cases {
        let repo = fixture_with(&format!("        checkout:\n          {option}\n"), "");
        let (verdict, reason) = reason_of(&repo, "test");
        assert_eq!(verdict, "runs", "{option}: {reason}");
        assert!(reason.contains(expected), "{option}: {reason}");
        // The planner's checkout takes none of them.
        assert_eq!(planner_checkout(&repo), None, "{option}");
    }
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
        for mode in ["planner", "in_job"] {
            let repo = fixture_with(&format!("        checkout:\n          {checkout}\n"), "");
            let config = std::fs::read_to_string(repo.path().join(".cigen/config.yml")).unwrap();
            let config = config.replace("skip: planner", &format!("skip: {mode}"));
            repo.write(".cigen/config.yml", &config).generate();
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

/// Every job checks out elsewhere, so the planner plans none of them.
fn nothing_planned() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         build:\n        image: rust:latest\n        inputs: ['src/**']\n        \
         checkout:\n          path: app\n        \
         steps:\n          - run: { name: Build, command: sh app/src/build.sh }\n",
    )
    .write("src/build.sh", "echo building\n");
    repo
}

const WARNING: &str = "warning: workflow `ci` has `skip: planner`, but the planner can plan none of its jobs, so it gets no planner and every job runs every time:\n  - `build`: its checkout sets `path`, `repository` or `github-server-url`";

#[test]
fn generate_and_validate_say_why_nothing_is_planned() {
    let repo = nothing_planned();
    let stderr = |args: &[&str]| {
        let output = support::cigen()
            .current_dir(repo.path())
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    let generated = stderr(&["generate", "--config", ".cigen"]);
    assert!(generated.contains(WARNING), "{generated}");
    let validated = stderr(&["validate", "--config", ".cigen"]);
    assert!(validated.contains(WARNING), "{validated}");

    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--config", ".cigen", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["valid"], true);
    let warnings = report["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{report}");
    assert_eq!(warnings[0]["code"], "nothing_planned", "{report}");

    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let generated: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        generated["warnings"][0]["code"], "nothing_planned",
        "{generated}"
    );
    assert!(
        warnings[0]["message"]
            .as_str()
            .unwrap()
            .contains("`build`: its checkout sets `path`"),
        "{report}"
    );
}

#[test]
fn a_planned_workflow_or_one_without_the_planner_gets_no_warning() {
    let repo = fixture_with("", "");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--config", ".cigen"])
        .output()
        .unwrap();
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("warning"),
        "{output:?}"
    );

    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n        \
         inputs: ['src/**']\n        checkout:\n          path: app\n        steps:\n          - run: make\n",
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("warning"),
        "{output:?}"
    );
}
