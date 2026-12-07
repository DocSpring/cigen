//! Jobs that can never skip (#389): `validate` names each one with the reason `explain` gives,
//! and `replay` counts a job whose hash holds a value used once (here a local action that runs
//! a script through its action path, which cigen can't follow) as always running.

mod support;

use support::fixture_repo::FixtureRepo;
use support::replay::{counts, report};
use support::replay_history::{DAY, IMAGE, START};

const ACTION: &str = "runs:\n  using: composite\n  steps:\n    - run: $GITHUB_ACTION_PATH/script.sh\n      shell: bash\n";

/// `api` uses the local action, `moves` changes into a directory from a variable, `plain`
/// could skip, `setup` has no inputs (it runs on every push by design).
fn config() -> String {
    let job = |id: &str, steps: &str| {
        format!("      {id}:\n        {IMAGE}\n        inputs: ['src/**']\n        steps:\n{steps}")
    };
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n{}{}{}      setup:\n        {IMAGE}\n        steps:\n          - run: make setup\n",
        job("api", "          - uses: ./.github/actions/run-api-tests\n"),
        job("moves", "          - run: cd \"$DIR\" && make test\n"),
        job("plain", "          - run: cargo test\n"),
    )
}

/// Three commits: c1 adds everything, c2 and c3 change only the README.
fn repo() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config())
        .write("src/lib.rs", "v1")
        .write("README.md", "v1")
        .write(".github/actions/run-api-tests/action.yml", ACTION)
        .write(".github/actions/run-api-tests/script.sh", "echo api\n");
    repo.commit_at("c1", START);
    repo.write("README.md", "v2");
    repo.commit_at("c2", START + DAY);
    repo.write("README.md", "v3");
    repo.commit_at("c3", START + 2 * DAY);
    repo
}

#[test]
fn validate_names_every_job_that_can_never_skip() {
    let repo = repo();
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let warnings: Vec<&str> = report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["code"] == "job_never_skips")
        .map(|w| w["message"].as_str().unwrap())
        .collect();
    assert_eq!(warnings.len(), 2, "{warnings:#?}");
    assert!(
        warnings[0].starts_with("job `api` never skips: ")
            && warnings[0].contains("uses its action path other than as a literal file under it")
            && warnings[0].contains("this hash is used once"),
        "{}",
        warnings[0]
    );
    assert!(
        warnings[1]
            .starts_with("job `moves` never skips: a step uses a directory cigen can't place"),
        "{}",
        warnings[1]
    );
}

#[test]
fn replay_counts_a_job_with_a_hash_used_once_as_always_running() {
    let report = report(repo().path(), &["--last", "3"], &[]);
    assert_eq!(counts(&report, "api"), (3, 0));
    assert_eq!(report["jobs"]["api"]["always_runs"], true, "{report:#}");
    let because = report["jobs"]["api"]["always_runs_because"][0]
        .as_str()
        .unwrap();
    assert!(because.contains("this hash is used once"), "{because}");
    // A job that can skip still does.
    assert_eq!(counts(&report, "plain"), (1, 2));
    assert_eq!(report["jobs"]["plain"]["always_runs"], false);
}
