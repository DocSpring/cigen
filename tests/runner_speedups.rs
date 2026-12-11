//! `runner_speedups:`: one step before the checkout on a GitHub-hosted Linux runner, held to
//! GitHub's own machines by its `if:`, in no job's hash, and no bar to a job skipping.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

const STEP: &str = "Speed up the runner";

/// A project with job `test` (`job` lines in it) in workflow `ci` (`workflow` lines), with
/// `top` lines at the top level.
fn config(top: &str, workflow: &str, job: &str) -> String {
    format!(
        "provider: github\n{top}workflows:\n  ci:\n{workflow}    jobs:\n      test:\n        image: ubuntu-latest\n{job}        \
         inputs: ['src/**']\n        steps:\n          - run: {{ name: Run tests, command: cat src/lib.rs }}\n"
    )
}

fn repo(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n");
    repo
}

/// The generated `test` job's steps.
fn steps(repo: &FixtureRepo) -> Vec<serde_yaml::Value> {
    let text = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    workflow["jobs"]["test"]["steps"]
        .as_sequence()
        .unwrap()
        .clone()
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).to_string()
}

#[test]
fn the_step_comes_first_before_the_checkout() {
    let repo = repo(&config("", "", ""));
    repo.generate();
    let steps = steps(&repo);
    assert_eq!(steps[0]["name"], STEP, "{steps:?}");
    assert_eq!(steps[0]["if"], "runner.environment == 'github-hosted'");
    assert_eq!(steps[0]["run"], "eval \"$CIGEN_SPEEDUPS\"");
    assert!(
        steps[1]["uses"]
            .as_str()
            .unwrap()
            .starts_with("actions/checkout@"),
        "{steps:?}"
    );
}

/// The generated workflow's `env:`.
fn workflow_env(repo: &FixtureRepo) -> serde_yaml::Value {
    let text = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    workflow["env"].clone()
}

#[test]
fn the_script_is_written_once_beside_the_workflows_own_env() {
    let repo = repo(&config(
        "",
        "    github:\n      env:\n        LANG: C.UTF-8\n",
        "",
    ));
    repo.generate();
    let env = workflow_env(&repo);
    assert_eq!(env["LANG"], "C.UTF-8", "{env:?}");
    assert!(
        env["CIGEN_SPEEDUPS"]
            .as_str()
            .unwrap()
            .contains("checkout.workers 0")
    );
    // No job runs it: no script.
    let off = repo_off();
    off.generate();
    assert!(workflow_env(&off).get("CIGEN_SPEEDUPS").is_none());
}

fn repo_off() -> FixtureRepo {
    repo(&config("runner_speedups: false\n", "", ""))
}

#[test]
fn false_at_any_level_turns_it_off() {
    for (top, workflow, job) in [
        ("runner_speedups: false\n", "", ""),
        ("", "    runner_speedups: false\n", ""),
        ("", "", "        runner_speedups: false\n"),
        (
            "runner_speedups: { nodiscard: false, git: false }\n",
            "    runner_speedups: { apt: false }\n",
            "",
        ),
    ] {
        let repo = repo(&config(top, workflow, job));
        repo.generate();
        assert!(
            steps(&repo).iter().all(|step| step["name"] != STEP),
            "{top}{workflow}{job}"
        );
    }
    // A lower level turns one back on.
    let repo = repo(&config(
        "runner_speedups: false\n",
        "",
        "        runner_speedups: { git: true }\n",
    ));
    repo.generate();
    let off = steps(&repo)[0]["env"]["CIGEN_SPEEDUPS_OFF"].clone();
    assert_eq!(off, "nodiscard apt", "{off:?}");
}

#[test]
fn the_setting_is_in_no_jobs_hash() {
    let plain = repo(&config("", "", ""));
    plain.commit("initial");
    let before = hash(&plain);
    for (top, workflow, job) in [
        ("runner_speedups: false\n", "", ""),
        ("", "    runner_speedups: { apt: false }\n", ""),
        ("", "", "        runner_speedups: { docker_ram_disk: 8g }\n"),
    ] {
        let repo = repo(&config(top, workflow, job));
        repo.commit("initial");
        assert_eq!(before, hash(&repo), "{top}{workflow}{job}");
    }
}

#[test]
fn an_unknown_speedup_or_a_ram_disk_size_a_shell_would_read_is_refused() {
    let unknown = repo(&config(
        "",
        "",
        "        runner_speedups: { swap: false }\n",
    ));
    assert!(unknown.try_generate().is_err());
    // The size matters only with the restart, in a job that uses Docker.
    let docker = config(
        "",
        "",
        "        runner_speedups: { docker_ram_disk: '8g; id' }\n",
    )
    .replace("command: cat src/lib.rs", "command: docker build .");
    let size = repo(&docker);
    let error = size.try_generate().unwrap_err();
    assert!(error.contains("isn't a tmpfs size"), "{error}");
}

#[test]
fn a_job_with_the_step_still_skips_and_mockci_holds_the_step_back() {
    let repo = repo(&config("", "", ""));
    repo.generate();
    let mut sim = simulator(&repo);
    let first = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(tests_ran(&first));
    assert!(!first.job("test").ran(STEP), "{first}");
    repo.write("README.md", "docs\n");
    let second = sim.run(WORKFLOW, &push(&repo.commit("docs"))).unwrap();
    assert!(!tests_ran(&second), "{second}");
}
