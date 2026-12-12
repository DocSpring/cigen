//! cigen's pass markers live under `~/.cache/cigen/skip-cache/<job>` (#318). On a self-hosted
//! runner that home persists between jobs and repositories, so a marker left there must never
//! skip a job: a skip depends only on the cache key. A home cigen can't write (a container that
//! runs as a user who doesn't own `/github/home`) costs the record, never the job. And the
//! planner's lookups, the gate's saves and an in-job skip flow name the same path, a string with
//! no expression in it, as actions/cache's version needs.

mod support;

use cigen_mockci::Outcome;
use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

/// A repository with one `test` job (inputs `src/**`) in `mode`, generated.
fn repo_in(mode: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: {mode}\n    jobs:\n      \
             test:\n        image: rust:latest\n        inputs: ['src/**']\n        \
             steps:\n          - run: {{ name: Run tests, command: sh src/test.sh }}\n"
        ),
    )
    .write("src/test.sh", "echo testing\n")
    .generate();
    repo
}

/// `cigen hash --job test` in `repo`, as the job computes it.
fn job_hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .last()
        .unwrap()
        .to_string()
}

#[test]
fn a_marker_another_run_left_in_a_shared_home_never_skips_a_job() {
    for mode in ["in_job", "planner"] {
        let repo = repo_in(mode);
        let mut sim = simulator(&repo);
        let home = sim.shared_home().unwrap();
        let sha = repo.commit("initial");
        let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(first.job("test").ran(TEST_STEP), "{mode}\n{first}");

        repo.write("src/test.sh", "echo testing again\n");
        let sha = repo.commit("change");
        // Another repository's run, or an older one, left a marker named for exactly the hash
        // this commit has: only a cache hit may skip.
        let markers = home.join(".cache/cigen/skip-cache/test");
        std::fs::create_dir_all(&markers).unwrap();
        std::fs::write(markers.join(job_hash(&repo)), "left behind\n").unwrap();
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        let job = run.job("test");
        assert_eq!(job.result, Outcome::Success, "{mode}\n{run}");
        assert!(job.ran(TEST_STEP), "{mode}\n{run}");
    }
}

#[test]
fn a_home_cigen_cant_write_costs_the_record_never_the_job() {
    for mode in ["in_job", "planner"] {
        let repo = repo_in(mode);
        let mut sim = simulator(&repo);
        let home = sim.shared_home().unwrap();
        // `~/.cache` is a file, so nothing under it can be made, whoever the job runs as.
        std::fs::write(home.join(".cache"), "not a directory\n").unwrap();
        let sha = repo.commit("initial");
        for attempt in ["first", "again"] {
            let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
            assert_eq!(run.conclusion, Outcome::Success, "{mode} {attempt}\n{run}");
            let job = run.job("test");
            assert_eq!(job.result, Outcome::Success, "{mode} {attempt}\n{run}");
            // Nothing was recorded, so the same commit runs again.
            assert!(job.ran(TEST_STEP), "{mode} {attempt}\n{run}");
            assert!(
                run.to_string()
                    .contains("cigen couldn't write its pass marker"),
                "{mode} {attempt}\n{run}"
            );
        }
    }
}

/// Every actions/cache step's `path:` in `workflow`, by the job and step names it's in, with the
/// steps inside cigen's skip actions under `root` (their `inputs.job` is the job the step names,
/// which GitHub substitutes before actions/cache reads the path).
fn cache_paths(root: &std::path::Path, workflow: &Value) -> Vec<(String, String, String)> {
    let mut paths = Vec::new();
    for (job, body) in workflow["jobs"].as_mapping().unwrap() {
        let Some(steps) = body["steps"].as_sequence() else {
            continue;
        };
        for step in steps {
            let uses = step["uses"].as_str().unwrap_or_default();
            if let Some(action) = uses.strip_prefix("./.github/cigen/") {
                let file = root.join(".github/cigen").join(action).join("action.yml");
                let action: Value =
                    serde_yaml::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
                let named = step["with"]["job"].as_str().unwrap();
                for inner in action["runs"]["steps"].as_sequence().unwrap() {
                    if inner["uses"]
                        .as_str()
                        .unwrap_or_default()
                        .starts_with("actions/cache")
                    {
                        let path = inner["with"]["path"].as_str().unwrap();
                        paths.push((
                            job.as_str().unwrap().to_string(),
                            inner["name"].as_str().unwrap_or_default().to_string(),
                            path.replace("${{ inputs.job }}", named),
                        ));
                    }
                }
            } else if uses.starts_with("actions/cache") {
                paths.push((
                    job.as_str().unwrap().to_string(),
                    step["name"].as_str().unwrap_or_default().to_string(),
                    step["with"]["path"].as_str().unwrap().to_string(),
                ));
            }
        }
    }
    paths
}

#[test]
fn every_lookup_restore_and_save_names_one_path_with_no_expression() {
    for mode in ["in_job", "planner"] {
        let repo = repo_in(mode);
        let text = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
        let workflow: Value = serde_yaml::from_str(&text).unwrap();
        let paths = cache_paths(repo.path(), &workflow);
        assert!(!paths.is_empty(), "{mode}\n{text}");
        for (job, step, path) in &paths {
            assert_eq!(
                path, "~/.cache/cigen/skip-cache/test",
                "{mode}: {job} / {step}\n{text}"
            );
        }
        assert!(!text.contains(".cigen/skip-cache"), "{mode}\n{text}");
        assert!(!text.contains(".cigen/cache"), "{mode}\n{text}");
    }
}
