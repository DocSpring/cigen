//! A job that leaves a merged key empty after `extends:` (`env:` with nothing under it, or
//! `inputs: []`) adds nothing to it: the templates' entries stay, in the workflow and in
//! `cigen explain`.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::WORKFLOW;

const TEMPLATES: &str = "templates:
  base:
    env: { A: '1' }
    github: { timeout-minutes: 10 }
    checkout: { fetch-depth: 5 }
    inputs: ['base/**']
";

fn fixture(job_keys: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: github\n{TEMPLATES}"),
    )
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        &format!(
            "extends: base\nimage: rust:latest\n{job_keys}steps:\n  - run: {{ name: Run tests, command: echo test }}\n"
        ),
    )
    .write("base/a.txt", "\n")
    .generate();
    repo
}

fn explain(repo: &FixtureRepo) -> serde_json::Value {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test", "--config", ".cigen", "--format", "json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn an_empty_map_or_list_in_the_job_keeps_the_templates_entries() {
    for job_keys in [
        "env:\ngithub:\ncheckout:\ninputs:\n",
        "env: {}\ngithub: {}\ncheckout: {}\ninputs: []\n",
    ] {
        let repo = fixture(job_keys);
        let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
        let parsed: serde_yaml::Value = serde_yaml::from_str(&workflow).unwrap();
        let job = &parsed["jobs"]["test"];
        assert_eq!(job["env"]["A"], "1", "{job_keys}\n{workflow}");
        assert_eq!(job["timeout-minutes"], 10, "{job_keys}\n{workflow}");
        assert!(
            workflow.contains("fetch-depth: 5"),
            "{job_keys}\n{workflow}"
        );

        let explained = explain(&repo);
        let keys: Vec<&str> = explained["templates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|origin| origin["key"].as_str().unwrap())
            .collect();
        for key in ["env.A", "github.timeout-minutes", "checkout.fetch-depth"] {
            assert!(keys.contains(&key), "{job_keys}: no {key} in {explained}");
        }
        let inputs: Vec<&str> = explained["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|input| input["entry"].as_str().unwrap())
            .collect();
        assert_eq!(inputs, ["base/**"], "{job_keys}\n{explained}");
    }
}

/// A later template's empty map doesn't wipe an earlier one's.
#[test]
fn an_empty_map_in_a_later_template_keeps_the_earlier_ones() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\ntemplates:\n  base: { env: { A: '1' } }\n  empty: { image: rust:latest, env: }\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        "extends: [base, empty]\nsteps:\n  - run: echo test\n",
    )
    .generate();
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let parsed: serde_yaml::Value = serde_yaml::from_str(&workflow).unwrap();
    assert_eq!(parsed["jobs"]["test"]["env"]["A"], "1", "{workflow}");
}
