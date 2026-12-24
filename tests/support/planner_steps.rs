//! Running the steps cigen generated, as GitHub would: a step's script with bash in a git
//! repository holding a fixture, and what it wrote to `$GITHUB_OUTPUT`.

use super::fixture_repo::FixtureRepo;
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;

/// The `run:` script of the step with `id` in `job`, and its literal environment variables (an
/// expression, such as the planner's hash, is left out and so empty).
pub fn step_script<'a>(
    workflow: &'a Value,
    job: &str,
    id: &str,
) -> (&'a str, Vec<(String, String)>) {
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
pub fn run_step(dir: &Path, step: (&str, Vec<(String, String)>)) -> BTreeMap<String, String> {
    let script = step.0;
    let (outputs, stdout, _) = run_step_printing(dir, step);
    assert!(
        !stdout.contains("::warning"),
        "the step warned:\n{script}\n{stdout}"
    );
    outputs
}

/// [`run_step`], allowing warnings: what it wrote to `$GITHUB_OUTPUT`, its stdout and its stderr.
pub fn run_step_printing(
    dir: &Path,
    (script, env): (&str, Vec<(String, String)>),
) -> (BTreeMap<String, String>, String, String) {
    let output_file = tempfile::NamedTempFile::new().unwrap();
    // A hash step with `--export-env github` appends its command inputs' values here.
    let env_file = tempfile::NamedTempFile::new().unwrap();
    // Its own `RUNNER_TEMP`, as each job has on GitHub: the hash step keeps its file-hash cache
    // there, and a shared fallback (`/tmp/cigen`) would mix every test's and checkout's caches.
    let runner_temp = tempfile::tempdir().unwrap();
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
        .env("RUNNER_TEMP", runner_temp.path())
        .env("CIGEN_EXPECT", "")
        .env("CIGEN_NODE_RELEASES", "")
        .env("CIGEN_NODE_DIST_URL", super::node_dist_url())
        .env("CIGEN_RUST_DIST_URL", super::rust_dist_url())
        .env("CIGEN_IMAGE_DIGESTS", super::image_digests_url())
        // Action refs and files from the same stand-ins as `support::cigen`, so a planned job
        // that uses an action hashes alike in both, and no test asks github.com (#1005).
        .env("CIGEN_ACTION_REFS_FILE", super::action_refs_url())
        .env("CIGEN_ACTION_FILES", super::action_files_url())
        .env("GITHUB_ENV", env_file.path())
        .env("CIGEN_COMMAND_OUTPUTS_FILE", super::command_outputs_url())
        .envs(env.iter().cloned());
    let mut keep: Vec<&str> = env.iter().map(|(name, _)| name.as_str()).collect();
    keep.push("GITHUB_OUTPUT");
    keep.push("GITHUB_ENV");
    for name in super::inherited_to_drop(&keep) {
        command.env_remove(name);
    }
    let output = command.output().expect("run bash");
    assert!(
        output.status.success(),
        "{script}\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let outputs = std::fs::read_to_string(output_file.path())
        .unwrap()
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    (outputs, stdout, stderr)
}

/// A git repository holding a copy of the fixture at `source`.
pub fn repository(source: &Path) -> FixtureRepo {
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

/// Every golden fixture's generated workflow that has a planner: its path and the root of its
/// fixture.
pub fn planned_fixture_workflows() -> Vec<(PathBuf, PathBuf)> {
    let fixtures = super::repo_root().join("integration_tests");
    let mut found = Vec::new();
    for entry in WalkDir::new(&fixtures).sort_by_file_name() {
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
        let root = path.parent().unwrap().parent().unwrap().parent().unwrap();
        found.push((path.to_path_buf(), root.to_path_buf()));
    }
    found
}

/// The planner's decide step as GitHub would run it on a first, unforced attempt of a push, with
/// every cache lookup a hit and each job's hash the one `planned`: its script and environment.
/// Under a merge queue the push looks for its merge group's passes too: none here (no run, no
/// file), so the plan is the lookups' alone.
pub fn decide_with_every_hit(
    workflow: &Value,
    planned: &BTreeMap<String, String>,
) -> (String, Vec<(String, String)>) {
    let (script, mut env) = step_script(workflow, "cigen_plan", "decide");
    // Each planned job's lookup or hash, and the merge group run, reach the script through the
    // step's `env` (#584): every lookup hits, and no merge group ran.
    let step = workflow["jobs"]["cigen_plan"]["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|step| step["id"].as_str() == Some("decide"))
        .unwrap();
    let lookup =
        // A producer that saves its own record hits on any entry its prefix matched.
        regex::Regex::new(
            r"^\$\{\{ steps\.lookup_[A-Za-z0-9_-]+\.outputs\.(cache-hit|cache-matched-key != '') \}\}$",
        )
        .unwrap();
    for (name, value) in step["env"].as_mapping().into_iter().flatten() {
        let (Some(name), Some(value)) = (name.as_str(), value.as_str()) else {
            continue;
        };
        let filled = if lookup.is_match(value) {
            Some("true".to_string())
        } else if value == "${{ steps.cigen_queue.outputs.run_id }}" {
            Some(String::new())
        } else {
            // A job's hash by its key (`--github-job <job>#<key>`).
            plan_keys(script)
                .into_iter()
                .find(|(key, _)| value == format!("${{{{ steps.hashes.outputs.hash_{key} }}}}"))
                .and_then(|(_, id)| planned.get(&id).cloned())
        };
        if let Some(filled) = filled {
            env.push((name.to_string(), filled));
        }
    }
    // GitHub fills these from expressions.
    for (name, value) in [
        ("CIGEN_RUN_ATTEMPT", "1"),
        ("CIGEN_FORCE", ""),
        ("CIGEN_EVENT", "push"),
    ] {
        env.push((name.to_string(), value.to_string()));
    }
    assert!(
        !script.contains("${{"),
        "the plan step pastes an expression: {script}"
    );
    (script.to_string(), env)
}

/// The key `id`'s lookup step in `cigen_plan` looks for, with `hash` in it, or `None` with no
/// such step. A restored producer's lookup is a prefix (the key and a `/`) so that it matches
/// the entry saved under the key and a timestamp: the `/` is left off.
pub fn lookup_key(workflow: &Value, id: &str, hash: &str) -> Option<String> {
    let lookup = workflow["jobs"]["cigen_plan"]["steps"]
        .as_sequence()?
        .iter()
        .find(|step| step["name"].as_str() == Some(&format!("Look up {id}")))?;
    // The job's hash, under its key (`plan_keys`).
    let key = regex::Regex::new(r"\$\{\{ steps\.hashes\.outputs\.hash_[0-9]+ \}\}")
        .unwrap()
        .replace(lookup["with"]["key"].as_str()?, hash)
        .into_owned();
    if lookup["with"]["restore-keys"].is_string() {
        let prefix = key.strip_suffix('/');
        assert!(prefix.is_some(), "`{id}`'s prefix lookup {key} has no `/`");
        return prefix.map(str::to_string);
    }
    Some(key)
}

/// Each planned job's key in `workflow`'s plan job, which its outputs go under (`hash_<key>`,
/// `plan_<key>`): the plan's `--github-job <job>#<key>` arguments, as key and job.
pub fn plan_keys(workflow: &str) -> BTreeMap<String, String> {
    workflow
        .split("--github-job ")
        .skip(1)
        .filter_map(|rest| {
            let spec = rest.trim_start_matches('\'');
            let spec = &spec[..spec
                .find([':', ' ', '\'', '\n', '\\'])
                .unwrap_or(spec.len())];
            let (job, key) = spec.split_once('#')?;
            Some((key.to_string(), job.to_string()))
        })
        .collect()
}

/// Planned job `job`'s output `prefix` (`hash`, `plan`...) in `workflow`'s plan job:
/// `<prefix>_<key>`.
pub fn plan_output(workflow: &str, prefix: &str, job: &str) -> String {
    let key = plan_keys(workflow)
        .into_iter()
        .find_map(|(key, planned)| (planned == job).then_some(key))
        .unwrap_or_else(|| panic!("`{job}` isn't planned in:\n{workflow}"));
    format!("{prefix}_{key}")
}

/// The planned jobs' hashes from the hashes step's outputs (`hash_<key>`), by job.
pub fn planned_hashes(
    workflow: &str,
    outputs: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let keys = plan_keys(workflow);
    outputs
        .iter()
        .filter_map(|(output, hash)| {
            let job = keys.get(output.strip_prefix("hash_")?)?;
            Some((job.clone(), hash.clone()))
        })
        .collect()
}
