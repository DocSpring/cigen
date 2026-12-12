//! A job's `checkout:` options and the GitHub planner (`skip: planner`). The planner hashes the
//! files its own checkout gives, so it can plan a job only when the job's checkout gives the same
//! files at the same commit: options that leave the files alone never stop it, `lfs` and
//! `filter` need every planned job to agree (and then the planner checks out with them too),
//! everything else (`ref`, `sparse-checkout`, history, `path`, …) leaves the job out. A job that
//! checks out submodules is planned: the planner hashes each submodule's pin from the index,
//! with no need to check them out. When nothing can be planned, `cigen generate` and `cigen validate` say why
//! (`tests/nothing_planned_warning.rs`).

mod support;

use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;
use support::plan_reasons::{reason_of, reasons};
use support::planner::{PLANNED, change, fixture_with, green, ran, run};
use support::skip::{push, simulator};

/// The options the planner job's checkout copies from its jobs, or `None` if none: its `with:` without
/// its own `persist-credentials: false`, which it checks is there.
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
    let mut with = checkout.get("with").cloned()?;
    // Its own default, whatever its jobs set (`tests/checkout_credentials.rs`).
    let own = with.as_mapping_mut()?.remove("persist-credentials");
    assert_eq!(
        own,
        Some(Value::Bool(false)),
        "the planner drops the token: {with:?}"
    );
    (!with.as_mapping()?.is_empty()).then_some(with)
}

/// Whether the planner's steps run cigen's install script from the shared file under
/// `.github/cigen/`, not inline.
fn planner_runs_the_shared_install_script(repo: &FixtureRepo) -> bool {
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: Value = serde_yaml::from_str(&text).unwrap();
    workflow["jobs"]["cigen_plan"]["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .any(|step| {
            step["run"]
                .as_str()
                .is_some_and(|run| run.contains(".github/cigen/install.sh"))
        })
}

#[test]
fn options_that_leave_the_files_alone_keep_a_job_planned() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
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
    assert!(planner_runs_the_shared_install_script(&repo));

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
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = every_job_checks_out_with(
        "        checkout:\n          lfs: true\n          filter: blob:none\n          \
         fetch-depth: 1\n",
    );
    for job in PLANNED {
        assert_eq!(reason_of(&repo, job).0, "looks_up", "{:?}", reasons(&repo));
    }
    // `lfs` and `filter` change the files, so the planner shares them; `fetch-depth` doesn't,
    // so it doesn't.
    let with = planner_checkout(&repo).expect("the planner checks out with the shared options");
    assert_eq!(
        serde_yaml::to_string(&with).unwrap(),
        "filter: blob:none\nlfs: true\n"
    );
    // A `filter` may leave `.github/cigen/` out of the checkout, so the planner's install
    // script is inline, as every job's is with that option.
    assert!(!planner_runs_the_shared_install_script(&repo));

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

/// The pins come from the index, so the planner's own checkout needs no submodules.
#[test]
fn a_job_that_checks_out_submodules_stays_planned() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for option in ["submodules: true", "submodules: recursive"] {
        let repo = fixture_with(&format!("        checkout:\n          {option}\n"), "");
        let (verdict, reason) = reason_of(&repo, "test");
        assert_eq!(verdict, "looks_up", "{option}: {reason}");
        assert_eq!(planner_checkout(&repo), None, "{option}");
    }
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
        ("new-option: x", "doesn't know"),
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
