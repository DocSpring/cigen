//! GitHub's step groups (`parallel:`, and `wait:`, `wait-all:` and `cancel:` for
//! `background: true` steps) pass through as written. A job that checks its own pass skips the
//! steps of a `parallel:` group like any other, and a job with a background step waits for it
//! before recording its pass, since a background step's failure only fails the job at a wait.

mod support;

use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

fn repo(skip: &str, steps: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n{skip}    jobs:\n      lint:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n{steps}"
        ),
    )
    .write("src/app.js", "console.log(1)\n");
    repo
}

const PARALLEL: &str = "          - parallel:\n              - name: Lint JS\n                run: npm run lint:js\n              \
    - name: Lint CSS\n                run: npm run lint:css\n          - name: Wait\n            wait-all:\n";

fn steps(repo: &FixtureRepo) -> Vec<Value> {
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: Value = serde_yaml::from_str(&text).unwrap();
    workflow["jobs"]["lint"]["steps"]
        .as_sequence()
        .unwrap()
        .clone()
}

fn named<'a>(steps: &'a [Value], name: &str) -> (usize, &'a Value) {
    steps
        .iter()
        .enumerate()
        .find(|(_, step)| step["name"] == name)
        .unwrap_or_else(|| panic!("no step `{name}` in {steps:?}"))
}

#[test]
fn a_parallel_group_passes_through_and_its_steps_skip_with_the_job() {
    let repo = repo("", PARALLEL);
    repo.generate();
    let steps = steps(&repo);
    let group = steps
        .iter()
        .find(|step| step.get("parallel").is_some())
        .expect("the group is generated");
    let inner = group["parallel"].as_sequence().unwrap();
    assert_eq!(inner.len(), 2);
    for step in inner {
        let condition = step["if"].as_str().unwrap();
        assert!(
            condition.contains("steps.cigen.outputs.run != 'false'"),
            "{condition}"
        );
    }
    assert!(group.get("if").is_none(), "{group:?}");
    // GitHub refuses `if:` on a wait step.
    let (_, wait) = named(&steps, "Wait");
    assert!(wait.get("if").is_none(), "{wait:?}");
    assert_eq!(wait["wait-all"], Value::Null);
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .env_remove("GITHUB_OUTPUT")
        .args(["hash", "--job", "lint"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[test]
fn a_change_to_a_step_in_a_group_changes_the_jobs_hash() {
    let before = hash(&repo("", PARALLEL));
    let after = hash(&repo("", &PARALLEL.replace("lint:css", "lint:styles")));
    assert_ne!(before, after);
}

const BACKGROUND: &str = "          - name: Start server\n            id: server\n            run: npm start\n            \
    background: true\n          - run: npm test\n";

#[test]
fn a_job_with_a_background_step_waits_for_it_before_recording_its_pass() {
    let repo = repo("", BACKGROUND);
    repo.generate();
    let steps = steps(&repo);
    let (wait, step) = named(
        &steps,
        "Wait for background steps before recording the pass",
    );
    assert_eq!(step["wait-all"], Value::Null);
    // The step that records the pass: skip-end.
    let record = (steps.iter())
        .position(|step| step["uses"] == "./.github/cigen/skip-end")
        .unwrap_or_else(|| panic!("no skip-end in {steps:?}"));
    assert!(wait < record, "{steps:?}");

    let planned = self::repo("    skip: planner\n", BACKGROUND);
    planned.generate();
    let steps = self::steps(&planned);
    let (wait, _) = named(
        &steps,
        "Wait for background steps before recording the pass",
    );
    let (passed, _) = named(&steps, "Mark the job passed");
    assert!(wait < passed, "{steps:?}");

    // Without a background step, nothing waits.
    let plain = self::repo("", "          - run: npm test\n");
    plain.generate();
    assert!(
        !self::steps(&plain)
            .iter()
            .any(|step| step.get("wait-all").is_some())
    );
}

/// A step in a group is rendered as a top-level step is: cigen's `run: { name, command }` form
/// comes out as GitHub's own `name:` and `run:`, which GitHub requires there too.
#[test]
fn a_cigen_style_step_in_a_group_is_rendered_as_github_syntax() {
    let repo = repo(
        "",
        "          - parallel:\n              - run: { name: Lint JS, command: npm run lint:js }\n              \
         - name: Lint CSS\n                run: npm run lint:css\n",
    );
    repo.generate();
    let steps = steps(&repo);
    let group = steps
        .iter()
        .find(|step| step.get("parallel").is_some())
        .expect("the group is generated");
    let first = &group["parallel"][0];
    assert_eq!(first["name"], "Lint JS", "{group:?}");
    assert_eq!(
        first["run"].as_str().map(str::trim),
        Some("npm run lint:js"),
        "{group:?}"
    );
    assert_eq!(group["parallel"][1]["name"], "Lint CSS", "{group:?}");
}

/// `background:` from an expression may be true when the job runs, so the job waits as for a
/// literal `true`: anything else would record a pass before a background failure could fail it.
#[test]
fn a_background_step_from_an_expression_is_waited_for() {
    let repo = repo(
        "",
        "          - name: Start server\n            run: npm start\n            \
         background: ${{ github.event_name == 'push' }}\n          - run: npm test\n",
    );
    repo.generate();
    let steps = steps(&repo);
    let (wait, _) = named(
        &steps,
        "Wait for background steps before recording the pass",
    );
    // The step that records the pass: skip-end.
    let record = (steps.iter())
        .position(|step| step["uses"] == "./.github/cigen/skip-end")
        .unwrap_or_else(|| panic!("no skip-end in {steps:?}"));
    assert!(wait < record, "{steps:?}");
}

#[test]
fn a_group_inside_a_group_is_an_error() {
    let repo = repo(
        "",
        "          - parallel:\n              - parallel:\n                  - run: npm test\n",
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("can't hold another step group"), "{stderr}");
}

#[test]
fn a_parallel_that_isnt_a_list_of_steps_is_an_error() {
    let repo = repo("", "          - parallel: npm test\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("`parallel:` must be a list of steps"),
        "{stderr}"
    );
}
