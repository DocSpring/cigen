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
    /// `name:`; one with an expression (`${{ }}`) matches as a pattern, the expression a wildcard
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
        let name = job.get("name").and_then(Value::as_str).map(str::to_string);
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
    /// Whether the workflow file named no jobs (or wasn't read).
    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }

    /// The id of the job a run shows as `shown`, when the workflow file names it.
    pub fn id_of(&self, shown: &str) -> Option<&str> {
        let exact = |shown: &str| {
            self.jobs
                .iter()
                .find(|(id, entry)| *id == shown || entry.name.as_deref() == Some(shown))
                .map(|(id, _)| id.as_str())
        };
        // A name with an expression, matched as a pattern: only when one job's name matches, as
        // two (`Test ${{ matrix.os }}` and `Test ${{ matrix.node }}`) can't be told apart.
        let pattern = |shown: &str| {
            let mut matching = self.jobs.iter().filter(|(_, entry)| {
                entry
                    .name
                    .as_deref()
                    .is_some_and(|name| name.contains("${{") && matches_pattern(name, shown))
            });
            match (matching.next(), matching.next()) {
                (Some((id, _)), None) => Some(id.as_str()),
                _ => None,
            }
        };
        // The name as shown, then the calling job of a reusable workflow's (before ` / `), then a
        // matrix instance's name without its values (in parentheses after it): each exactly
        // first, then as a pattern, so an expression name never hides an exact one.
        let mut names = vec![shown];
        if let Some((caller, _)) = shown.split_once(" / ") {
            names.push(caller);
        }
        for at in 0..names.len() {
            if let Some((name, _)) = names[at]
                .strip_suffix(')')
                .and_then(|rest| rest.rsplit_once(" ("))
            {
                names.push(name);
            }
        }
        names
            .iter()
            .find_map(|name| exact(name))
            .or_else(|| names.iter().find_map(|name| pattern(name)))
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

/// Whether `shown` is what `name` could expand to: its text outside `${{ }}` in order, each
/// expression any text.
fn matches_pattern(name: &str, shown: &str) -> bool {
    let mut literals = Vec::new();
    let mut rest = name;
    while let Some(open) = rest.find("${{") {
        literals.push(&rest[..open]);
        rest = rest[open..]
            .find("}}")
            .map_or("", |close| &rest[open + close + 2..]);
    }
    literals.push(rest);
    let (first, last) = (literals[0], literals[literals.len() - 1]);
    let Some(mut middle) = shown.strip_prefix(first) else {
        return false;
    };
    if literals.len() == 1 {
        return middle.is_empty();
    }
    let Some(inner) = middle.strip_suffix(last) else {
        return false;
    };
    middle = inner;
    for literal in &literals[1..literals.len() - 1] {
        match middle.find(literal) {
            Some(at) => middle = &middle[at + literal.len()..],
            None => return false,
        }
    }
    true
}
