//! The facts of a job and its steps, as plain JSON, every scalar a string.

use crate::analyze::positions::{Node, Seg};
use serde_json::{Map, Value as Json, json};
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::path::Path;

use super::Job;

pub(super) fn job_facts(
    id: &str,
    job: &Value,
    text: &str,
    nodes: &BTreeMap<Vec<Seg>, Node>,
) -> Job {
    let get = |key: &str| job.get(key).map(scalar).unwrap_or_default();
    let strategy = job.get("strategy");
    let steps: Vec<Json> = match job.get("steps") {
        Some(Value::Sequence(steps)) => steps
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let path = [
                    Seg::Key("jobs".into()),
                    Seg::Key(id.into()),
                    Seg::Key("steps".into()),
                    Seg::Index(index),
                ];
                let mut facts = step_facts(index, step);
                let comments = comments(text, nodes.get(path.as_slice()));
                facts["ref_major"] = Json::from(ref_major(
                    facts["ref"].as_str().unwrap_or_default(),
                    &comments,
                ));
                facts["comments"] = Json::String(comments);
                facts
            })
            .collect(),
        _ => Vec::new(),
    };
    // What the steps before each one did: the actions they used and the commands they ran, so
    // a rule can tell whether a checkout or a package manager's setup came first.
    let mut steps = steps;
    let mut before_actions: Vec<Json> = Vec::new();
    let mut before_run = String::new();
    for step in &mut steps {
        step["before_actions"] = Json::Array(before_actions.clone());
        step["before_run"] = Json::String(before_run.clone());
        if let Some(action) = step["action"].as_str().filter(|a| !a.is_empty()) {
            before_actions.push(Json::String(action.to_string()));
        }
        if let Some(run) = step["run"].as_str().filter(|r| !r.is_empty()) {
            before_run.push_str(run);
            before_run.push('\n');
        }
    }
    let run_text = steps
        .iter()
        .filter_map(|step| step["run"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let facts = json!({
        "id": id,
        "name": get("name"),
        "runs_on": get("runs-on"),
        "runner_labels": runner_labels(job),
        "uses": get("uses"),
        "concurrency": get("concurrency"),
        "timeout_minutes": get("timeout-minutes"),
        "matrix": strategy.and_then(|s| s.get("matrix")).is_some(),
        "fail_fast": strategy.and_then(|s| s.get("fail-fast")).map(scalar).unwrap_or_default(),
        "run_text": run_text,
        "service_health_intervals_ms": super::services::health_intervals_ms(job),
        "actions": steps.iter().filter_map(|step| step["action"].as_str()).filter(|a| !a.is_empty()).collect::<Vec<_>>(),
        // Every step's `uses:`, local actions (`./…`) included.
        "step_uses": steps.iter().filter_map(|step| step["uses"].as_str()).filter(|u| !u.is_empty()).collect::<Vec<_>>(),
        // Each `run:` step's text, in order, for rules about a job's size.
        "run_steps": steps.iter().filter_map(|step| step["run"].as_str()).filter(|r| !r.is_empty()).collect::<Vec<_>>(),
        "if": get("if"),
        "needs": match job.get("needs") {
            Some(Value::Sequence(needs)) => needs.iter().map(scalar).collect(),
            Some(Value::Null) | None => Vec::new(),
            Some(need) => vec![scalar(need)],
        },
        "services": match job.get("services") {
            Some(Value::Mapping(services)) => services.keys().map(scalar).collect(),
            _ => Vec::new(),
        },
    });
    Job {
        id: id.to_string(),
        facts,
        steps,
    }
}

pub(super) fn step_facts(index: usize, step: &Value) -> Json {
    let uses = step.get("uses").map(scalar).unwrap_or_default();
    let (name, reference) = uses.split_once('@').unwrap_or((uses.as_str(), ""));
    let local = uses.starts_with("./") || uses.starts_with("docker://");
    // `owner/repo`, lowercased, for an action in another repository.
    let action = if local || uses.is_empty() {
        String::new()
    } else {
        name.split('/')
            .take(2)
            .collect::<Vec<_>>()
            .join("/")
            .to_lowercase()
    };
    let mut with = Map::new();
    if let Some(Value::Mapping(mapping)) = step.get("with") {
        for (key, value) in mapping {
            with.insert(scalar(key), Json::String(scalar(value)));
        }
    }
    json!({
        "index": index,
        "name": step.get("name").map(scalar).unwrap_or_default(),
        "uses": uses,
        "action": action,
        "ref": reference,
        "local": local,
        "with": with,
        "run": step.get("run").map(scalar).unwrap_or_default(),
    })
}

/// The package manager the root `package.json` names (`packageManager`, or
/// `devEngines.packageManager.name`), such as `npm@11.0.0`; empty when it names none, or when
/// it isn't a regular file of at most [`super::files::MAX_BYTES`] (a link, a FIFO, `/dev/zero`).
pub(super) fn node_package_manager(root: &Path) -> String {
    let path = root.join("package.json");
    let Ok(bytes) = super::super::safe_file::read(&path, super::files::MAX_BYTES) else {
        return String::new();
    };
    let Ok(manifest) = serde_json::from_slice::<Json>(&bytes) else {
        return String::new();
    };
    manifest["packageManager"]
        .as_str()
        .or_else(|| manifest["devEngines"]["packageManager"]["name"].as_str())
        .unwrap_or_default()
        .to_string()
}

/// The major version a step's ref names (`v4` → 4, `v4.2.1` → 4), or what a `# v4` comment
/// beside a commit says; 0 when neither says.
fn ref_major(reference: &str, comments: &str) -> i64 {
    let parse = |text: &str| -> Option<i64> {
        let digits: String = text
            .trim()
            .trim_start_matches('v')
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse().ok()
    };
    parse(reference)
        .or_else(|| {
            comments
                .split_whitespace()
                .find_map(|word| word.starts_with('v').then(|| parse(word)).flatten())
        })
        .unwrap_or(0)
}

/// The `#` comments on a step's lines, joined: often why a step is the way it is ("full history
/// is needed for …"), which a rule can respect.
fn comments(text: &str, node: Option<&Node>) -> String {
    let Some(node) = node else {
        return String::new();
    };
    let mut found = Vec::new();
    for line in text
        .lines()
        .skip(node.key_line - 1)
        .take(node.end_line.saturating_sub(node.key_line) + 1)
    {
        // A `#` after a space (or starting the line) starts a comment; inside a quoted value it
        // may not, which only adds text a rule matches against.
        if let Some(at) = line.find(" #").map(|at| at + 1).or_else(|| {
            line.trim_start()
                .starts_with('#')
                .then(|| line.find('#').unwrap_or(0))
        }) {
            found.push(line[at + 1..].trim());
        }
    }
    found.join("\n")
}

/// A value as one string: a scalar's text, anything else as compact YAML.
/// The runners a job may run on, one entry each: its `runs-on`, or for `${{ matrix.<key> }}`
/// each value the matrix gives that key (its list and its `include:` entries). A runner named
/// by several labels (`[self-hosted, linux]`) is one entry, the labels joined with `,`, so a
/// rule matching one hosted label never mistakes it for that label. A `runs-on` cigen can't
/// resolve (another expression, a `group:`) gives its text as written.
fn runner_labels(job: &Value) -> Vec<String> {
    let one = |value: &Value| match value {
        Value::Sequence(labels) => labels.iter().map(scalar).collect::<Vec<_>>().join(","),
        other => scalar(other),
    };
    let Some(runs_on) = job.get("runs-on") else {
        return Vec::new();
    };
    let key = runs_on.as_str().and_then(|text| {
        let inner = text.trim().strip_prefix("${{")?.strip_suffix("}}")?.trim();
        let key = inner.strip_prefix("matrix.")?;
        key.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            .then_some(key)
    });
    let matrix = job
        .get("strategy")
        .and_then(|strategy| strategy.get("matrix"));
    let (Some(key), Some(matrix)) = (key, matrix) else {
        return vec![one(runs_on)];
    };
    let mut labels: Vec<String> = match matrix.get(key) {
        Some(Value::Sequence(values)) => values.iter().map(one).collect(),
        Some(other) => vec![one(other)],
        None => Vec::new(),
    };
    if let Some(Value::Sequence(include)) = matrix.get("include") {
        labels.extend(include.iter().filter_map(|entry| entry.get(key)).map(one));
    }
    if labels.is_empty() {
        return vec![one(runs_on)];
    }
    labels.dedup();
    labels
}

pub(super) fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Null => String::new(),
        other => serde_yaml::to_string(other)
            .map(|text| text.trim_end().to_string())
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::node_package_manager;
    use super::runner_labels;

    fn labels(job: &str) -> Vec<String> {
        runner_labels(&serde_yaml::from_str(job).unwrap())
    }

    #[test]
    fn a_runner_from_the_matrix_is_each_value_the_matrix_gives() {
        assert_eq!(labels("runs-on: ubuntu-latest"), ["ubuntu-latest"]);
        assert_eq!(
            labels("runs-on: [self-hosted, linux]"),
            ["self-hosted,linux"]
        );
        assert_eq!(
            labels(
                "runs-on: ${{ matrix.os }}\nstrategy:\n  matrix:\n    os: [ubuntu-latest, windows-latest]\n    include:\n      - os: macos-latest\n"
            ),
            ["ubuntu-latest", "windows-latest", "macos-latest"]
        );
        assert_eq!(
            labels(
                "runs-on: ${{ matrix.os }}\nstrategy:\n  matrix:\n    os: [[self-hosted, big]]\n"
            ),
            ["self-hosted,big"]
        );
        // A matrix that doesn't give the key, or an expression cigen doesn't read, is left as written.
        assert_eq!(
            labels("runs-on: ${{ matrix.os }}\nstrategy:\n  matrix:\n    python: ['3.12']\n"),
            ["${{ matrix.os }}"]
        );
        assert_eq!(
            labels("runs-on: ${{ inputs.runner }}"),
            ["${{ inputs.runner }}"]
        );
        assert!(labels("steps: []").is_empty());
    }

    /// `package.json` is read as the workflows are: a link (to a file outside, or a device) is
    /// never followed, so it names no package manager (#402).
    #[cfg(unix)]
    #[test]
    fn a_linked_package_json_is_never_read() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = "{\"packageManager\": \"pnpm@10.0.0\"}";
        std::fs::write(dir.path().join("real.json"), manifest).unwrap();
        std::os::unix::fs::symlink("real.json", dir.path().join("package.json")).unwrap();
        assert_eq!(node_package_manager(dir.path()), "");
        std::fs::remove_file(dir.path().join("package.json")).unwrap();
        std::fs::write(dir.path().join("package.json"), manifest).unwrap();
        assert_eq!(node_package_manager(dir.path()), "pnpm@10.0.0");
    }
}
