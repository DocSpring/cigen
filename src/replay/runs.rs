//! How many runs a job is on one push, and which jobs don't run on a push at all.
//!
//! - A cigen `matrix:` job is one job per instance the core expands (`test-1_80`, ...).
//! - A GitHub `strategy.matrix` job is one run per entry, counted when the matrix lists its
//!   entries (dimensions, `include` and `exclude`); one built from an expression counts as one.
//! - An entry on a Windows runner can't install cigen for its skip steps yet (DocSpring/cigen#45).
//! - A job whose `github:` block has an `if:`, and every job that needs it, is left out: replay
//!   can't evaluate the condition, and many (pull requests only, tags only) never hold on a push.

use crate::schema::{CigenConfig, Job};
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

/// A job's runs on one push: `count` in all, `windows` of them on Windows runners.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entries {
    pub count: u64,
    pub windows: u64,
    /// The count comes from the matrix's own entries (`false`: an expression, counted as one).
    pub listed: bool,
}

/// The runs of `job` on one push: one, or one per entry of its GitHub `strategy.matrix`.
pub fn entries(job: &Job) -> Entries {
    let block = job.github.as_ref();
    let runner = match block.and_then(|b| b.get("runs-on")) {
        Some(runs_on) => labels(runs_on),
        None => vec![job.image.clone()],
    };
    let runner = runner.as_slice();
    let matrix = block
        .and_then(|b| b.get("strategy"))
        .and_then(|s| s.get("matrix"));
    let Some(matrix) = matrix else {
        return Entries {
            count: 1,
            windows: u64::from(is_windows(runner, &Mapping::new())),
            listed: true,
        };
    };
    match matrix_entries(matrix) {
        Some(list) => Entries {
            count: list.len() as u64,
            windows: list.iter().filter(|e| is_windows(runner, e)).count() as u64,
            listed: true,
        },
        None => Entries {
            count: 1,
            windows: u64::from(is_windows(runner, &Mapping::new())),
            listed: false,
        },
    }
}

/// The entries of a GitHub matrix, as GitHub builds them: the combinations of its dimensions,
/// minus `exclude`, with each `include` merged into every combination whose original values it
/// doesn't overwrite, or added as an entry of its own. `None` when any part is an expression.
fn matrix_entries(matrix: &Value) -> Option<Vec<Mapping>> {
    let matrix = matrix.as_mapping()?;
    let mut dims: Vec<(Value, Vec<Value>)> = Vec::new();
    for (key, values) in matrix {
        if matches!(key.as_str(), Some("include" | "exclude")) {
            continue;
        }
        dims.push((key.clone(), values.as_sequence()?.clone()));
    }
    let list = |key: &str| -> Option<Vec<Mapping>> {
        match matrix.get(key) {
            None => Some(Vec::new()),
            Some(Value::Sequence(items)) => items.iter().map(|i| i.as_mapping().cloned()).collect(),
            Some(_) => None,
        }
    };
    let (include, exclude) = (list("include")?, list("exclude")?);

    let mut combos: Vec<Mapping> = if dims.is_empty() {
        Vec::new()
    } else {
        vec![Mapping::new()]
    };
    for (key, values) in &dims {
        combos = combos
            .iter()
            .flat_map(|combo| {
                values.iter().map(move |value| {
                    let mut next = combo.clone();
                    next.insert(key.clone(), value.clone());
                    next
                })
            })
            .collect();
    }
    combos.retain(|combo| {
        !exclude
            .iter()
            .any(|ex| ex.iter().all(|(k, v)| combo.get(k) == Some(v)))
    });
    let original: BTreeSet<String> = dims
        .iter()
        .filter_map(|(key, _)| key.as_str().map(str::to_string))
        .collect();
    let base = combos.len();
    for entry in &include {
        let mut merged = false;
        for combo in combos.iter_mut().take(base) {
            let keeps_originals = entry.iter().all(|(k, v)| {
                !k.as_str().is_some_and(|k| original.contains(k)) || combo.get(k) == Some(v)
            });
            if keeps_originals {
                for (k, v) in entry {
                    combo.insert(k.clone(), v.clone());
                }
                merged = true;
            }
        }
        if !merged {
            combos.push(entry.clone());
        }
    }
    Some(combos)
}

/// The labels of a `runs-on`: a label, a list of them (`[self-hosted, windows]`), or a mapping
/// with `labels:` (and maybe `group:`).
fn labels(runs_on: &Value) -> Vec<String> {
    match runs_on {
        Value::String(label) => vec![label.clone()],
        Value::Sequence(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        Value::Mapping(map) => map.get("labels").map(labels).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Whether any of the runner's labels, with `${{ matrix.<key> }}` filled in from `entry`, names
/// a Windows runner (`windows-latest`, or `windows` among a self-hosted runner's labels).
fn is_windows(runner: &[String], entry: &Mapping) -> bool {
    runner.iter().any(|label| {
        let mut label = label.clone();
        for (key, value) in entry {
            let (Some(key), Some(value)) = (key.as_str(), value.as_str()) else {
                continue;
            };
            for form in [
                format!("${{{{ matrix.{key} }}}}"),
                format!("${{{{matrix.{key}}}}}"),
            ] {
                label = label.replace(&form, value);
            }
        }
        label.trim().to_ascii_lowercase().starts_with("windows")
    })
}

/// One job as the core generates it: a job as written, or one instance of a cigen `matrix:` job.
pub struct Instance {
    /// What it's generated as (`test`, `test-1_80`), which keys its pass markers
    pub name: String,
    /// A matrix instance's entry as JSON, which its hash step passes to `cigen hash --matrix`
    pub entry: Option<String>,
    pub job: Job,
}

impl Instance {
    pub fn whole(id: &str, job: &Job) -> Self {
        Self {
            name: id.to_string(),
            entry: None,
            job: job.clone(),
        }
    }
}

/// The jobs the core generates from `job_id`: the job itself, or one per instance of its cigen
/// `matrix:`, each with its entry.
pub fn instances(config: &CigenConfig, job_id: &str) -> anyhow::Result<Vec<Instance>> {
    let job = &config.jobs[job_id];
    if job.matrix.is_none() {
        return Ok(vec![Instance::whole(job_id, job)]);
    }
    crate::orchestrator::job_instances(config, job_id)?
        .into_iter()
        .map(|instance| {
            Ok(Instance {
                name: instance.instance_id,
                entry: Some(serde_json::to_string(&instance.matrix_values)?),
                job: instance.job,
            })
        })
        .collect()
}

/// Jobs that don't run on a push to the branch as far as replay can tell, with why: those whose
/// `github:` block has an `if:`, and every job that needs one of them, directly or not.
pub fn left_out_jobs(config: &CigenConfig) -> BTreeMap<String, String> {
    let mut left_out: BTreeMap<String, String> = config
        .jobs
        .iter()
        .filter_map(|(id, job)| {
            let condition = job.github.as_ref()?.get("if")?;
            let text = match condition {
                Value::String(text) => text.clone(),
                other => serde_yaml::to_string(other)
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
            };
            Some((
                id.clone(),
                format!("its `if: {text}` may not hold on a push"),
            ))
        })
        .collect();
    loop {
        let more: Vec<(String, String)> = config
            .jobs
            .iter()
            .filter(|(id, _)| !left_out.contains_key(*id))
            .filter_map(|(id, job)| {
                let need = job.needs.iter().find(|need| left_out.contains_key(*need))?;
                Some((id.clone(), format!("it needs `{need}`, which is left out")))
            })
            .collect();
        if more.is_empty() {
            return left_out;
        }
        left_out.extend(more);
    }
}

#[cfg(test)]
mod tests {
    use super::{entries, matrix_entries};
    use crate::schema::Job;

    fn job(github: &str) -> Job {
        let text = format!("image: '${{{{ matrix.os }}}}'\ngithub:\n{github}");
        serde_yaml::from_str(&text).expect("a job")
    }

    fn count(matrix: &str) -> Option<usize> {
        matrix_entries(&serde_yaml::from_str(matrix).unwrap()).map(|e| e.len())
    }

    #[test]
    fn a_matrix_counts_its_entries_as_github_builds_them() {
        assert_eq!(count("{ rust: [a, b], os: [x, y, z] }"), Some(6));
        assert_eq!(
            count("{ rust: [a, b], os: [x, y], exclude: [{ rust: a, os: x }] }"),
            Some(3)
        );
        // Merged into the matching combination, or added when it would overwrite one.
        assert_eq!(
            count("{ rust: [a, b], include: [{ rust: a, extra: 1 }] }"),
            Some(2)
        );
        assert_eq!(count("{ rust: [a, b], include: [{ rust: c }] }"), Some(3));
        assert_eq!(count("{ include: [{ os: x }, { os: y }] }"), Some(2));
    }

    #[test]
    fn a_matrix_from_an_expression_isnt_counted() {
        assert_eq!(count("'${{ fromJSON(needs.plan.outputs.matrix) }}'"), None);
        assert_eq!(count("{ rust: '${{ fromJSON(inputs.rust) }}' }"), None);
        let entries = entries(&job("  strategy:\n    matrix: '${{ fromJSON(x) }}'\n"));
        assert_eq!((entries.count, entries.listed), (1, false));
    }

    #[test]
    fn windows_entries_are_counted() {
        let entries = entries(&job(
            "  strategy:\n    matrix:\n      include:\n        - { os: ubuntu-latest }\n        - { os: windows-latest }\n        - { os: windows-11-arm }\n",
        ));
        assert_eq!((entries.count, entries.windows), (3, 2));
    }

    #[test]
    fn a_windows_label_among_several_is_a_windows_runner() {
        for runs_on in [
            "[self-hosted, windows, x64]",
            "{ group: builders, labels: [windows-2025] }",
            "[self-hosted, '${{ matrix.os }}']",
        ] {
            let github = format!(
                "  runs-on: {runs_on}\n  strategy:\n    matrix:\n      os: [windows-latest]\n"
            );
            assert_eq!(entries(&job(&github)).windows, 1, "{runs_on}");
        }
        let linux = job("  runs-on: [self-hosted, linux]\n");
        assert_eq!(entries(&linux).windows, 0);
    }
}
