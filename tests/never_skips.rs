//! Jobs that can never skip (#389): `validate` names each one with the reason `explain` gives,
//! and `replay` counts a job whose hash holds a value used once (here a local action that runs
//! a script through a variable set to its action path, which cigen can't follow) as always running.

mod support;

use support::fixture_repo::FixtureRepo;
use support::replay::{counts, report};
use support::replay_history::{DAY, IMAGE, START};

const ACTION: &str = "runs:\n  using: composite\n  steps:\n    - run: DIR=\"$GITHUB_ACTION_PATH\"; sh \"$DIR/script.sh\"\n      shell: bash\n";

/// `api` uses the local action; `tagged` too, and a second one, beside an action by tag; `after_api` needs `api`
/// and `after_mat` needs `mat`, a matrix job that uses the local action; `moves` changes into a
/// directory from a variable; `plain` could skip; `setup` has no inputs (it runs on every push
/// by design).
fn config() -> String {
    let job = |id: &str, extra: &str, steps: &str| {
        format!(
            "      {id}:\n        {IMAGE}\n        inputs: ['src/**']\n{extra}        steps:\n{steps}"
        )
    };
    let local = "          - uses: ./.github/actions/run-api-tests\n";
    let make = "          - run: make\n";
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n{}{}{}{}{}{}{}      setup:\n        {IMAGE}\n        steps:\n          - run: make setup\n",
        job("api", "", local),
        job(
            "tagged",
            "",
            &format!(
                "          - uses: actions/checkout@v4\n{local}          - uses: ./.github/actions/lint\n"
            ),
        ),
        job("after_api", "        needs: [api]\n", make),
        job("mat", "        matrix:\n          shard: [a, b]\n", local),
        job("after_mat", "        needs: [mat]\n", make),
        job("moves", "", "          - run: cd \"$DIR\" && make test\n"),
        job("plain", "", "          - run: cargo test\n"),
    )
}
/// Three commits: c1 adds everything, c2 and c3 change only the README.
fn repo() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config())
        .write("src/lib.rs", "v1")
        .write("README.md", "v1")
        .write(".github/actions/run-api-tests/action.yml", ACTION)
        .write(".github/actions/run-api-tests/script.sh", "echo api\n")
        .write(".github/actions/lint/action.yml", ACTION)
        .write(".github/actions/lint/script.sh", "echo lint\n");
    repo.commit_at("c1", START);
    repo.write("README.md", "v2");
    repo.commit_at("c2", START + DAY);
    repo.write("README.md", "v3");
    repo.commit_at("c3", START + 2 * DAY);
    repo
}

const ACTION_PATH: &str = "uses its action path in a way cigen can't place";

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
    let named: Vec<&str> = warnings
        .iter()
        .map(|w| w.split('`').nth(1).unwrap())
        .collect();
    // In job order; `plain` can skip and `setup` runs by design.
    assert_eq!(
        named,
        ["after_api", "after_mat", "api", "mat", "moves", "tagged"],
        "{warnings:#?}"
    );
    let warning = |job: &str| warnings[named.iter().position(|n| *n == job).unwrap()];
    // A job warned through its need names the need, not a step it doesn't have.
    for (job, need) in [("after_api", "api"), ("after_mat", "mat")] {
        let text = warning(job);
        assert!(
            text.contains(&format!(
                "it needs `{need}`, whose hash holds a value used once"
            )) && !text.contains(ACTION_PATH),
            "{text}"
        );
    }
    for job in ["api", "mat", "tagged"] {
        let text = warning(job);
        assert!(
            text.contains(ACTION_PATH) && text.contains("this hash is used once"),
            "{text}"
        );
    }
    // The action also runs a path built from a variable, which the step reader refuses in the
    // action's step (#558).
    for job in ["api", "mat", "tagged"] {
        let text = warning(job);
        assert!(
            text.contains("in a step of the local action `./.github/actions/run-api-tests`"),
            "{text}"
        );
    }
    // Every value used once is named, not only the first.
    assert_eq!(
        warning("tagged").matches(ACTION_PATH).count(),
        2,
        "{}",
        warning("tagged")
    );
    assert!(
        // The word and its line, and what to change, as `generate` says (#430).
        warning("moves").contains("which cigen can't place")
            && warning("moves").contains("Write each directory as"),
        "{}",
        warning("moves")
    );
}

/// In every mode, a job whose hash holds a value used once always runs, an action by tag
/// beside it or not, and a job that can skip still does.
#[test]
fn replay_counts_a_job_with_a_hash_used_once_as_always_running() {
    let repo = repo();
    for mode in [None, Some("--assume-fixed-images"), Some("--no-resolve")] {
        let mut args = vec!["--last", "3"];
        args.extend(mode);
        let report = report(repo.path(), &args, &[]);
        for job in ["api", "tagged", "after_api"] {
            assert_eq!(counts(&report, job), (3, 0), "{mode:?} {job}");
            let totals = &report["jobs"][job];
            assert_eq!(totals["always_runs"], true, "{mode:?} {job}: {totals:#}");
            let because = totals["always_runs_because"].to_string();
            // By default the action tag gives its own reason; otherwise the value used once.
            if !(mode.is_none() && job == "tagged") {
                assert!(
                    because.contains("this hash is used once"),
                    "{mode:?} {job}: {because}"
                );
            }
        }
        assert_eq!(counts(&report, "plain"), (1, 2), "{mode:?}");
        assert_eq!(report["jobs"]["plain"]["always_runs"], false, "{mode:?}");
    }
}
