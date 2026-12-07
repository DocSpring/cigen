//! Job templates (`templates:` and a job's `extends:`): how their settings merge into a job,
//! what `cigen explain` says about where each came from, and that a job is hashed as merged, so
//! changing a template reruns exactly the jobs that extend it.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

const TEMPLATES: &str = "templates:
  base:
    image: rust:1.80
    env: { A: '1', B: '1' }
    inputs: ['base/**']
    github: { timeout-minutes: 10 }
  rspec:
    env: { B: '2', C: '3' }
    inputs: ['spec/**']
";

fn explain(repo: &FixtureRepo, job: &str) -> serde_json::Value {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", job, "--config", ".cigen", "--format", "json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn merged_fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: github\n{TEMPLATES}"),
    )
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        "extends: [base, rspec]\nimage: rust:1.81\nenv: { C: '4' }\ninputs: ['src/**']\n\
             steps:\n  - run: { name: Run tests, command: echo test }\n",
    )
    .write("src/lib.rs", "\n")
    .generate();
    repo
}

#[test]
fn maps_merge_by_key_values_are_replaced_and_inputs_join() {
    let repo = merged_fixture();
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let parsed: serde_yaml::Value = serde_yaml::from_str(&workflow).unwrap();
    let job = &parsed["jobs"]["test"];
    assert_eq!(job["env"]["A"], "1", "{workflow}");
    assert_eq!(job["env"]["B"], "2", "the later template wins\n{workflow}");
    assert_eq!(job["env"]["C"], "4", "the job wins\n{workflow}");
    assert_eq!(job["timeout-minutes"], 10, "{workflow}");
    assert_eq!(job["container"]["image"], "rust:1.81", "{workflow}");

    let explained = explain(&repo, "test");
    let inputs: Vec<&str> = explained["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|input| input["entry"].as_str().unwrap())
        .collect();
    assert_eq!(inputs, ["base/**", "spec/**", "src/**"], "{explained}");
}

#[test]
fn explain_says_where_each_setting_came_from_and_what_it_replaced() {
    let repo = merged_fixture();
    let explained = explain(&repo, "test");
    let origins = explained["templates"].as_array().unwrap();
    let find = |key: &str| {
        origins
            .iter()
            .find(|origin| origin["key"] == key)
            .unwrap_or_else(|| panic!("no {key} in {explained}"))
    };
    assert_eq!(find("env.A")["from"], "template base");
    let b = find("env.B");
    assert_eq!(b["from"], "template rspec");
    assert_eq!(b["replaced"]["value"], "\"1\"");
    assert_eq!(b["replaced"]["from"], "template base");
    let c = find("env.C");
    assert_eq!(c["from"], "the job");
    assert_eq!(c["replaced"]["from"], "template rspec");
    let image = find("image");
    assert_eq!(image["value"], "\"rust:1.81\"");
    assert_eq!(image["replaced"]["value"], "\"rust:1.80\"");

    let text = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test", "--config", ".cigen"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(
        text.contains("env.C = \"4\" (the job, replacing \"3\" from template rspec)"),
        "{text}"
    );
}

/// `.cigen/templates/<name>.yml` defines template `<name>`.
#[test]
fn a_template_can_be_its_own_file() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/templates/slow.yml",
            "github: { timeout-minutes: 60 }\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "extends: slow\nsteps:\n  - run: echo test\n",
        )
        .generate();
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    assert!(workflow.contains("timeout-minutes: 60"), "{workflow}");
}

/// Did job `id` do its work (rather than skip on a pass)?
fn did_work(run: &cigen_mockci::RunReport, id: &str) -> bool {
    run.job(id).ran(TEST_STEP)
}

#[test]
fn changing_a_template_reruns_exactly_the_jobs_that_extend_it() {
    let job = |extends: &str| {
        format!(
            "{extends}image: rust:latest\ninputs: ['src/**']\nsteps:\n  - run: {{ name: Run tests, command: echo \"$MODE\" }}\n"
        )
    };
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\ntemplates:\n  shared: { env: { MODE: fast } }\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/one.yml",
        &job("extends: shared\n"),
    )
    .write(
        ".cigen/workflows/ci/jobs/two.yml",
        &job("extends: shared\n"),
    )
    .write(".cigen/workflows/ci/jobs/other.yml", &job(""))
    .write("src/lib.rs", "\n")
    .generate();
    let mut sim = simulator(&repo);
    let first = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(
        did_work(&first, "one") && did_work(&first, "other"),
        "{first}"
    );
    let again = sim.run(WORKFLOW, &push(&repo.commit("again"))).unwrap();
    assert!(
        !did_work(&again, "one") && !did_work(&again, "other"),
        "{again}"
    );

    repo.write(
        ".cigen/config.yml",
        "provider: github\ntemplates:\n  shared: { env: { MODE: thorough } }\n",
    )
    .generate();
    let changed = sim
        .run(WORKFLOW, &push(&repo.commit("change the template")))
        .unwrap();
    assert!(did_work(&changed, "one"), "{changed}");
    assert!(did_work(&changed, "two"), "{changed}");
    assert!(!did_work(&changed, "other"), "{changed}");
}

/// A file only a template's inputs match changes: the jobs extending it rerun, and a job with the
/// same inputs of its own but not the template doesn't. A job that writes `inputs: []` keeps the
/// template's.
#[test]
fn a_file_only_a_templates_inputs_match_reruns_the_jobs_that_extend_it() {
    let job = |head: &str| {
        format!(
            "{head}image: rust:latest\nsteps:\n  - run: {{ name: Run tests, command: echo test }}\n"
        )
    };
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/templates/shared.yml", "inputs: ['lib/**']\n")
        .write(
            ".cigen/workflows/ci/jobs/one.yml",
            &job("extends: shared\ninputs: ['src/**']\n"),
        )
        .write(
            ".cigen/workflows/ci/jobs/empty.yml",
            &job("extends: shared\ninputs: []\n"),
        )
        .write(
            ".cigen/workflows/ci/jobs/other.yml",
            &job("inputs: ['src/**']\n"),
        )
        .write("src/lib.rs", "\n")
        .write("lib/x.txt", "1\n")
        .generate();
    let mut sim = simulator(&repo);
    sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    let again = sim.run(WORKFLOW, &push(&repo.commit("again"))).unwrap();
    assert!(
        !did_work(&again, "one") && !did_work(&again, "empty"),
        "{again}"
    );

    repo.write("lib/x.txt", "2\n");
    let changed = sim
        .run(WORKFLOW, &push(&repo.commit("change lib")))
        .unwrap();
    assert!(did_work(&changed, "one"), "{changed}");
    assert!(did_work(&changed, "empty"), "{changed}");
    assert!(!did_work(&changed, "other"), "{changed}");
}
