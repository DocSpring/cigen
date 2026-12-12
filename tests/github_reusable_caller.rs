//! A job whose `github:` block has `uses:` calls a reusable workflow. GitHub refuses `runs-on`
//! and `steps` on such a job, so cigen generates only its `github:` keys and `needs`. It runs no
//! steps of its own, so it never skips and the planner never plans it, and the config check
//! refuses anything only a job with steps can have.

mod support;

use serde_json::Value as Json;
use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

const CALLER: &str = "fuzzing:\n        needs: [build]\n        github:\n          \
    uses: ./.github/workflows/fuzzing.yml\n          if: github.event_name == 'pull_request'\n          \
    with: { rounds: 3 }\n          secrets: inherit\n";

fn config(skip: &str, caller: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n{skip}    jobs:\n      \
         build:\n        image: rust:latest\n        inputs: ['src/**']\n        \
         steps:\n          - run: cargo build\n      {caller}"
    )
}

fn generated(repo: &FixtureRepo) -> Value {
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    serde_yaml::from_str(&text).unwrap()
}

fn keys(job: &Value) -> Vec<String> {
    job.as_mapping()
        .unwrap()
        .keys()
        .map(|key| key.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_caller_job_is_its_github_keys_and_needs_with_no_runner_or_steps() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config("", CALLER))
        .generate();
    let workflow = generated(&repo);
    let job = &workflow["jobs"]["fuzzing"];
    assert_eq!(
        keys(job),
        ["if", "secrets", "uses", "with", "needs"],
        "{job:?}"
    );
    assert_eq!(job["uses"], Value::from("./.github/workflows/fuzzing.yml"));
    assert_eq!(job["secrets"], Value::from("inherit"));
    assert_eq!(job["with"]["rounds"], Value::from(3));
    assert_eq!(
        job["needs"],
        serde_yaml::from_str::<Value>("[build]").unwrap()
    );
}

#[test]
fn under_the_planner_a_caller_is_never_planned_and_its_needs_run() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config("    skip: planner\n", CALLER))
        .generate();
    let workflow = generated(&repo);
    let job = &workflow["jobs"]["fuzzing"];
    assert!(
        job.get("runs-on").is_none() && job.get("steps").is_none(),
        "{job:?}"
    );
    let needs: Vec<&str> = job["needs"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|need| need.as_str().unwrap())
        .collect();
    assert!(needs.contains(&"build"), "{needs:?}");

    let output = support::cigen()
        .current_dir(repo.path())
        .args(["plan", "--format", "json", "--workflow", "ci"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let plan: Json = serde_json::from_slice(&output.stdout).unwrap();
    let jobs = plan["workflows"][0]["jobs"].as_array().unwrap();
    let find = |id: &str| jobs.iter().find(|job| job["id"] == id).unwrap();
    assert_eq!(find("fuzzing")["verdict"], "runs", "{plan}");
    assert!(
        find("fuzzing")["reason"]
            .as_str()
            .unwrap()
            .contains("calls a reusable workflow"),
        "{plan}"
    );
    // It always runs, so what it needs runs too.
    assert_eq!(find("build")["verdict"], "runs", "{plan}");
}

fn validate_errors(caller: &str) -> Vec<String> {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config("", caller));
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--config", ".cigen", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["valid"], false, "{report}");
    report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|error| error["code"] == "reusable_caller")
        .map(|error| error["message"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn steps_inputs_and_keys_github_refuses_on_a_caller_are_errors() {
    let errors = validate_errors(&format!(
        "{CALLER}        inputs: ['fuzz/**']\n        steps:\n          - run: make fuzz\n"
    ));
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(
        errors
            .iter()
            .any(|error| error.contains("can't have `inputs`")),
        "{errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|error| error.contains("can't have `steps`")),
        "{errors:?}"
    );

    let errors = validate_errors(&format!("{CALLER}          runs-on: ubuntu-latest\n"));
    assert_eq!(
        errors,
        [
            "job `fuzzing` calls a reusable workflow, and GitHub doesn't allow `runs-on` on such a job"
        ]
    );
}

/// `report` needs `fuzzing`, which calls a reusable workflow cigen doesn't hash: what `report`
/// uses from it can change with that workflow's file on any commit, so `report` must never skip,
/// in either mode, and a change to the file can't leave it skipping.
fn with_report(skip: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &config(
            skip,
            &format!(
                "{CALLER}      report:\n        image: rust:latest\n        needs: [fuzzing]\n        \
                 inputs: ['src/**']\n        steps:\n          - run: cargo run --bin report\n"
            ),
        ),
    )
    .write(".github/workflows/fuzzing.yml", "on: workflow_call\njobs:\n  fuzz:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo fuzz\n")
    .write("src/main.rs", "fn main() {}\n")
    .generate();
    repo
}

fn plan_verdict(repo: &FixtureRepo, id: &str) -> (String, String) {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["plan", "--format", "json", "--workflow", "ci"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let plan: Json = serde_json::from_slice(&output.stdout).unwrap();
    let job = plan["workflows"][0]["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|job| job["id"] == id)
        .unwrap()
        .clone();
    (
        job["verdict"].as_str().unwrap().to_string(),
        job["reason"].as_str().unwrap_or_default().to_string(),
    )
}

#[test]
fn a_job_that_needs_a_caller_never_skips_in_either_mode() {
    // In-job: `report` gets no skip flow, before and after the reusable workflow changes.
    let repo = with_report("");
    for change in [false, true] {
        if change {
            repo.write(
                ".github/workflows/fuzzing.yml",
                "on: workflow_call\njobs:\n  fuzz:\n    runs-on: ubuntu-latest\n    steps:\n      - run: exit 1\n",
            )
            .generate();
        }
        let workflow = generated(&repo);
        let steps = workflow["jobs"]["report"]["steps"].as_sequence().unwrap();
        assert!(
            !steps
                .iter()
                .any(|step| step["name"] == "Compute source hash"
                    || step["uses"] == "./.github/cigen/skip-start"),
            "`report` must have no skip flow: {steps:?}"
        );
        // `build`, which needs nothing that always runs, still skips.
        let build = workflow["jobs"]["build"]["steps"].as_sequence().unwrap();
        assert!(
            build
                .iter()
                .any(|step| step["uses"] == "./.github/cigen/skip-start")
        );
    }

    // Planner: `report` always runs, and the plan says why.
    let repo = with_report("    skip: planner\n");
    for change in [false, true] {
        if change {
            repo.write(
                ".github/workflows/fuzzing.yml",
                "on: workflow_call\njobs:\n  fuzz:\n    runs-on: ubuntu-latest\n    steps:\n      - run: exit 1\n",
            )
            .generate();
        }
        let (verdict, reason) = plan_verdict(&repo, "report");
        assert_eq!(verdict, "runs", "{reason}");
        assert!(
            reason.contains("`fuzzing`, which it needs, calls a reusable workflow"),
            "{reason}"
        );
    }
}

/// A caller whose `if` decides itself (`failure()`, `always()`) keeps that `if` as written under
/// the planner, and doesn't make its needs run every time: a notify-on-failure caller must fire
/// when a job it needs fails, and the jobs before it keep their skip.
#[test]
fn a_caller_that_decides_itself_keeps_its_if_and_its_needs_keep_their_skip() {
    for condition in ["failure()", "always()"] {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
                 build:\n        image: rust:latest\n        inputs: ['src/**']\n        \
                 steps:\n          - run: cargo build\n      \
                 test:\n        image: rust:latest\n        needs: [build]\n        inputs: ['src/**']\n        \
                 steps:\n          - run: cargo test\n      \
                 notify:\n        needs: [test]\n        github:\n          \
                 uses: ./.github/workflows/notify.yml\n          if: {condition}\n"
            ),
        )
        .write("src/main.rs", "fn main() {}\n")
        .generate();
        let workflow = generated(&repo);
        let condition_written = workflow["jobs"]["notify"]["if"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(
            condition_written.contains(condition) && !condition_written.contains("needs.test"),
            "{condition}: {condition_written}"
        );
        let (verdict, reason) = plan_verdict(&repo, "notify");
        assert_eq!(verdict, "decides_itself", "{condition}: {reason}");
        for upstream in ["build", "test"] {
            let (verdict, reason) = plan_verdict(&repo, upstream);
            assert_eq!(verdict, "looks_up", "{condition} {upstream}: {reason}");
        }
    }
}
