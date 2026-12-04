//! Every golden fixture with a planner: the hash `cigen_plan` computes for each planned job is
//! the hash the job computes for itself. Each side runs the exact script cigen generated, in a
//! git repository holding the fixture. A difference would make every planned job miss its pass
//! (and print `cigen hash --expect`'s warning) on every run.

mod support;

use serde_yaml::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use support::fixture_repo::FixtureRepo;
use walkdir::WalkDir;

/// The `run:` script of the step with `id` in `job`, and its literal environment variables (an
/// expression, such as the planner's hash, is left out and so empty).
fn step_script<'a>(workflow: &'a Value, job: &str, id: &str) -> (&'a str, Vec<(String, String)>) {
    let step = workflow["jobs"][job]["steps"]
        .as_sequence()
        .unwrap_or_else(|| panic!("job `{job}` has no steps"))
        .iter()
        .find(|step| step["id"].as_str() == Some(id))
        .unwrap_or_else(|| panic!("job `{job}` has no `{id}` step"));
    let script = step["run"]
        .as_str()
        .unwrap_or_else(|| panic!("job `{job}`'s `{id}` step has no script"));
    let env = step["env"]
        .as_mapping()
        .into_iter()
        .flatten()
        .filter_map(|(name, value)| {
            let value = value.as_str()?;
            (!value.contains("${{"))
                .then(|| (name.as_str().unwrap().to_string(), value.to_string()))
        })
        .collect();
    (script, env)
}

/// Runs `script` with bash in `dir`, with `env`, as a step would, and returns what it wrote to
/// `$GITHUB_OUTPUT`.
fn run_step(dir: &Path, (script, env): (&str, Vec<(String, String)>)) -> BTreeMap<String, String> {
    let output_file = tempfile::NamedTempFile::new().unwrap();
    let cigen = assert_cmd::cargo::cargo_bin("cigen");
    let path = format!(
        "{}:{}",
        cigen.parent().unwrap().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut command = Command::new("bash");
    command
        .args(["-e", "-c", script])
        .current_dir(dir)
        .env("PATH", path)
        .env("GITHUB_OUTPUT", output_file.path())
        .env("CIGEN_EXPECT", "")
        .env("CIGEN_NODE_RELEASES", "")
        .env("CIGEN_NODE_DIST_URL", support::node_dist_url())
        .env("CIGEN_RUST_DIST_URL", support::rust_dist_url())
        .env("CIGEN_IMAGE_DIGESTS", support::image_digests_url())
        .envs(env);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    let output = command.output().expect("run bash");
    assert!(
        output.status.success(),
        "{script}\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("::warning"),
        "the step warned:\n{script}\n{stdout}"
    );
    std::fs::read_to_string(output_file.path())
        .unwrap()
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

/// A git repository holding a copy of the fixture at `source`.
fn repository(source: &Path) -> FixtureRepo {
    let repo = FixtureRepo::new();
    for entry in WalkDir::new(source) {
        let entry = entry.unwrap();
        if entry.file_type().is_file() {
            let relative = entry.path().strip_prefix(source).unwrap();
            let contents = std::fs::read_to_string(entry.path()).unwrap();
            repo.write(relative.to_str().unwrap(), &contents);
        }
    }
    repo.commit("fixture");
    repo
}

#[test]
fn every_planned_jobs_hash_matches_the_planners() {
    let fixtures = support::repo_root().join("integration_tests");
    let mut checked = 0;
    for entry in WalkDir::new(&fixtures) {
        let entry = entry.unwrap();
        let path = entry.path();
        let is_workflow = path.extension().is_some_and(|ext| ext == "yml")
            && path
                .parent()
                .is_some_and(|dir| dir.ends_with(".github/workflows"));
        if !is_workflow {
            continue;
        }
        let text = std::fs::read_to_string(path).unwrap();
        if !text.contains("cigen plan --github-hashes") {
            continue;
        }
        let fixture_root = path.parent().unwrap().parent().unwrap().parent().unwrap();
        let repo = repository(fixture_root);
        let workflow: Value = serde_yaml::from_str(&text).unwrap();

        let planned = run_step(repo.path(), step_script(&workflow, "cigen_plan", "hashes"));
        assert!(!planned.is_empty(), "{}", path.display());
        for (output, plan_hash) in &planned {
            let Some(job) = output.strip_prefix("hash_") else {
                continue;
            };
            // The Node releases the plan hashed, as the job's `needs.cigen_plan.outputs` give them.
            let (script, mut env) = step_script(&workflow, job, "compute_hash");
            if let Some(releases) = planned.get(&format!("node_releases_{job}")) {
                env.push(("CIGEN_NODE_RELEASES".to_string(), releases.clone()));
            }
            let own = run_step(repo.path(), (script, env));
            assert_eq!(
                own.get("job_hash"),
                Some(plan_hash),
                "{}: job `{job}`",
                path.display()
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "no fixture has a planner");
}
