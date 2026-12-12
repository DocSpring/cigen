//! `runner_speedups:`'s Docker restart in a job that can skip: a step of its own after the skip
//! check, so a job that skips never pays for it.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::WORKFLOW;

const STEP: &str = "Speed up the runner";

/// A project with job `test` in workflow `ci`, whose step runs `docker build`, with `top` lines
/// at the top level and `job` lines in the job.
fn config(top: &str, job: &str) -> String {
    format!(
        "provider: github\n{top}workflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n{job}        \
         inputs: ['src/**']\n        steps:\n          - run: {{ name: Run tests, command: docker build . }}\n"
    )
}

/// The generated `test` job's steps.
fn steps(config: &str) -> Vec<serde_yaml::Value> {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n");
    repo.generate();
    let text = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    workflow["jobs"]["test"]["steps"]
        .as_sequence()
        .unwrap()
        .clone()
}

const DOCKER_STEP: &str = "Speed up Docker";

/// The job's step that restarts Docker after its skip check.
fn docker_step(steps: &[serde_yaml::Value]) -> serde_yaml::Value {
    let step = steps.iter().find(|step| step["name"] == DOCKER_STEP);
    step.unwrap_or_else(|| panic!("no Docker step: {steps:?}"))
        .clone()
}

/// The index of the first step whose `uses:` or `name` contains `text`.
fn position(steps: &[serde_yaml::Value], text: &str) -> usize {
    let found = steps.iter().position(|step| {
        [&step["uses"], &step["name"], &step["run"]]
            .iter()
            .any(|value| value.as_str().is_some_and(|value| value.contains(text)))
    });
    found.unwrap_or_else(|| panic!("no step with {text}: {steps:?}"))
}

#[test]
fn a_job_that_skips_restarts_docker_only_after_its_skip_check() {
    let steps = steps(&config(
        "",
        "        runner_speedups: { docker_ram_disk: 8g }\n",
    ));
    // The rest stays first, before the checkout, without the restart.
    assert_eq!(steps[0]["name"], STEP, "{steps:?}");
    assert!(
        steps[0]["env"].get("CIGEN_SPEEDUPS_DOCKER").is_none(),
        "{steps:?}"
    );
    // The restart comes after the skip check, held to a run whose steps run, and before them.
    let docker = docker_step(&steps);
    assert_eq!(docker["run"], "eval \"$CIGEN_SPEEDUPS\"");
    assert_eq!(docker["continue-on-error"], true);
    assert_eq!(docker["env"]["CIGEN_SPEEDUPS_DOCKER"], "8g");
    assert_eq!(docker["env"]["CIGEN_SPEEDUPS_OFF"], "nodiscard git apt");
    let at = position(&steps, DOCKER_STEP);
    let tests = position(&steps, "docker build");
    let condition = docker["if"].as_str().unwrap();
    assert!(
        condition.starts_with("runner.environment == 'github-hosted' && ("),
        "{condition}"
    );
    let user_condition = steps[tests]["if"].as_str().unwrap();
    assert!(
        condition.contains(user_condition),
        "{condition} / {user_condition}"
    );
    assert!(at < tests, "{steps:?}");
    let check = steps[..at]
        .iter()
        .rposition(|step| {
            step["uses"]
                .as_str()
                .is_some_and(|uses| uses.contains("skip-start"))
                || step["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("cigen"))
        })
        .unwrap_or_else(|| panic!("no skip check before the Docker step: {steps:?}"));
    assert!(check < at);
}

#[test]
fn a_job_with_only_docker_left_gets_no_step_before_the_checkout() {
    let steps = steps(&config(
        "runner_speedups: { nodiscard: false, git: false, apt: false }\n",
        "",
    ));
    assert!(steps.iter().all(|step| step["name"] != STEP), "{steps:?}");
    assert_eq!(
        docker_step(&steps)["env"]["CIGEN_SPEEDUPS_DOCKER"],
        "metacopy"
    );
}

#[test]
fn a_job_with_no_skip_check_restarts_docker_in_its_first_step() {
    let steps = steps(&config("", "").replace("        inputs: ['src/**']\n", ""));
    assert_eq!(steps[0]["name"], STEP, "{steps:?}");
    assert_eq!(
        steps[0]["env"]["CIGEN_SPEEDUPS_DOCKER"], "metacopy",
        "{steps:?}"
    );
    assert!(
        steps.iter().all(|step| step["name"] != DOCKER_STEP),
        "{steps:?}"
    );
}
