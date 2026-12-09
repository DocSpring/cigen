//! The jobs a workflow's jobs need, from its file, keyed by the names a run shows them by: a
//! job's `name:` or its id, with a matrix instance's values after it (`test (2)`), and a reusable
//! workflow's jobs after the calling job's name (`deploy / upload`).

use anyhow::{Context, Result};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// Each job's id, the name it's shown by, and the ids it needs.
#[derive(Debug, Clone, Default)]
pub struct Needs {
    jobs: BTreeMap<String, Entry>,
}

#[derive(Debug, Clone)]
struct Entry {
    /// `name:`, unless it has an expression (`${{ }}`), which only the run can expand
    name: Option<String>,
    needs: Vec<String>,
}

/// The needs of every job in a workflow file's text.
pub fn workflow_needs(text: &str) -> Result<Needs> {
    let document: Value = serde_yaml::from_str(text).context("reading the workflow file")?;
    let Some(jobs) = document.get("jobs").and_then(Value::as_mapping) else {
        return Ok(Needs::default());
    };
    let mut needs = Needs::default();
    for (id, job) in jobs {
        let Some(id) = id.as_str() else { continue };
        let name = job
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.contains("${{"))
            .map(str::to_string);
        let list = match job.get("needs") {
            Some(Value::String(one)) => vec![one.clone()],
            Some(Value::Sequence(many)) => many
                .iter()
                .filter_map(|need| need.as_str().map(str::to_string))
                .collect(),
            _ => Vec::new(),
        };
        needs
            .jobs
            .insert(id.to_string(), Entry { name, needs: list });
    }
    Ok(needs)
}

impl Needs {
    /// The id of the job a run shows as `shown`, when the workflow file names it.
    pub fn id_of(&self, shown: &str) -> Option<&str> {
        let exact = |shown: &str| {
            self.jobs
                .iter()
                .find(|(id, entry)| *id == shown || entry.name.as_deref() == Some(shown))
                .map(|(id, _)| id.as_str())
        };
        if let Some(id) = exact(shown) {
            return Some(id);
        }
        // A reusable workflow's job: the calling job is before ` / `.
        if let Some((caller, _)) = shown.split_once(" / ") {
            return self.id_of(caller);
        }
        // A matrix instance: its values are in parentheses after the name.
        shown
            .strip_suffix(')')
            .and_then(|rest| rest.rsplit_once(" ("))
            .and_then(|(name, _)| exact(name))
    }

    /// The ids the job a run shows as `shown` needs.
    pub fn of(&self, shown: &str) -> &[String] {
        self.id_of(shown)
            .and_then(|id| self.jobs.get(id))
            .map_or(&[], |entry| entry.needs.as_slice())
    }

    /// Whether the job a run shows as `shown` is the job `id`.
    pub fn is(&self, shown: &str, id: &str) -> bool {
        self.id_of(shown) == Some(id)
    }
}
