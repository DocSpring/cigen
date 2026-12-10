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
/// by design). With `always`, the jobs whose steps cigen refuses set `always_run`, so the config
/// loads (`strict_inputs`).
fn config(always: bool) -> String {
    let always = if always {
        "        always_run: true\n"
    } else {
        ""
    };
    let job = |id: &str, extra: &str, steps: &str| {
        format!(
            "      {id}:\n        {IMAGE}\n        inputs: ['src/**']\n{extra}        steps:\n{steps}"
        )
    };
    let local = "          - uses: ./.github/actions/run-api-tests\n";
    let make = "          - run: make\n";
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n{}{}{}{}{}{}{}      setup:\n        {IMAGE}\n        steps:\n          - run: make setup\n",
        job("api", always, local),
        job(
            "tagged",
            always,
            &format!(
                "          - uses: actions/checkout@v4\n{local}          - uses: ./.github/actions/lint\n"
            ),
        ),
        job("after_api", "        needs: [api]\n", make),
        job(
            "mat",
            &format!("        matrix:\n          shard: [a, b]\n{always}"),
            local
        ),
        job("after_mat", "        needs: [mat]\n", make),
        job(
            "moves",
            always,
            "          - run: cd \"$DIR\" && make test\n"
        ),
        job("plain", "", "          - run: cargo test\n"),
    )
}
/// Three commits: c1 adds everything, c2 and c3 change only the README.
fn repo(always: bool) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(always))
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

/// Under `strict_inputs`, each step cigen refuses is an error naming its job and step.
#[test]
fn validate_refuses_each_step_cigen_cant_read() {
    let repo = repo(false);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let refused: Vec<String> = (report["errors"].as_array().unwrap().iter())
        .filter(|error| error["code"] == "refused_step")
        .map(|error| {
            let path: Vec<&str> = (error["path"].as_array().unwrap().iter())
                .map(|part| part.as_str().unwrap())
                .collect();
            format!("{} {}", path.join("."), error["message"].as_str().unwrap())
        })
        .collect();
    let at: Vec<&str> = refused
        .iter()
        .map(|error| error.split(' ').next().unwrap())
        .collect();
    assert_eq!(
        at,
        [
            "workflows.ci.jobs.api.steps.0",
            "workflows.ci.jobs.mat.steps.0",
            "workflows.ci.jobs.moves.steps.0",
            "workflows.ci.jobs.tagged.steps.1",
            "workflows.ci.jobs.tagged.steps.2",
        ],
        "{refused:#?}"
    );
    for error in refused.iter().filter(|error| !error.contains("moves")) {
        assert!(error.contains(ACTION_PATH), "{error}");
    }
}

/// Jobs that set `always_run` and the jobs that need them: `validate` names each that can never
/// skip, with the reason `explain` gives.
#[test]
fn validate_names_every_job_that_can_never_skip() {
    let repo = repo(true);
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
    // In job order; `plain` can skip, and `setup` and the jobs that set `always_run` run by
    // design (each refused step in them is named by `generate`, once).
    assert_eq!(named, ["after_api", "after_mat"], "{warnings:#?}");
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
}

/// In every mode, a job whose hash holds a value used once always runs (here through a need
/// that sets `always_run`), and a job that can skip still does.
#[test]
fn replay_counts_a_job_with_a_hash_used_once_as_always_running() {
    let repo = repo(true);
    for mode in [None, Some("--assume-fixed-images"), Some("--no-resolve")] {
        let mut args = vec!["--last", "3"];
        args.extend(mode);
        let report = report(repo.path(), &args, &[]);
        for job in ["api", "tagged", "after_api"] {
            assert_eq!(counts(&report, job), (3, 0), "{mode:?} {job}");
            let totals = &report["jobs"][job];
            assert_eq!(totals["always_runs"], true, "{mode:?} {job}: {totals:#}");
            let because = totals["always_runs_because"].to_string();
            // `api` and `tagged` set `always_run`; the job that needs `api` takes in its hash,
            // which holds a value used once.
            if job == "after_api" {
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
