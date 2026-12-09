//! The jobs a workflow's jobs need, from its file, keyed by the names a run shows them by: a
//! job's `name:` or its id, with a matrix instance's values after it (`test (2)`), and a reusable
//! workflow's jobs after the calling job's name (`deploy / upload`).

use anyhow::{Context, Result};
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Which jobs of the workflow file a name the run shows could be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup<'a> {
    One(&'a str),
    /// More than one, by their ids: the name doesn't say which
    Ambiguous(Vec<&'a str>),
    Unknown,
}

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

    /// Which of the workflow file's jobs the run shows as `shown`. The name as shown is tried
    /// before the forms the run adds to a name (a reusable workflow's caller before ` / `, a
    /// matrix instance's values in parentheses after it): first exactly, then a name with an
    /// expression as a pattern (`Build (${{ matrix.os }})` as `Build (linux)`) together with
    /// the added forms exactly (`Build`), then the added forms as patterns. Where a step finds
    /// more than one job, it's ambiguous: no job is guessed.
    pub fn lookup(&self, shown: &str) -> Lookup<'_> {
        let exact = |shown: &str| -> BTreeSet<&str> {
            self.jobs
                .iter()
                .filter(|(id, entry)| *id == shown || entry.name.as_deref() == Some(shown))
                .map(|(id, _)| id.as_str())
                .collect()
        };
        let pattern = |shown: &str| -> BTreeSet<&str> {
            self.jobs
                .iter()
                .filter(|(_, entry)| {
                    entry
                        .name
                        .as_deref()
                        .is_some_and(|name| name.contains("${{") && matches_pattern(name, shown))
                })
                .map(|(id, _)| id.as_str())
                .collect()
        };
        let mut added = Vec::new();
        if let Some((caller, _)) = shown.split_once(" / ") {
            added.push(caller);
        }
        for at in 0..=added.len() {
            let name = if at == 0 { shown } else { added[at - 1] };
            if let Some((name, _)) = name
                .strip_suffix(')')
                .and_then(|rest| rest.rsplit_once(" ("))
            {
                added.push(name);
            }
        }
        let steps: [BTreeSet<&str>; 3] = [
            exact(shown),
            pattern(shown)
                .into_iter()
                .chain(added.iter().flat_map(|name| exact(name)))
                .collect(),
            added.iter().flat_map(|name| pattern(name)).collect(),
        ];
        for found in steps {
            let mut ids = found.into_iter();
            match (ids.next(), ids.next()) {
                (Some(id), None) => return Lookup::One(id),
                (Some(first), Some(second)) => {
                    return Lookup::Ambiguous([first, second].into_iter().chain(ids).collect());
                }
                _ => {}
            }
        }
        Lookup::Unknown
    }

    /// The id of the job a run shows as `shown`, when the workflow file names one job by it.
    pub fn id_of(&self, shown: &str) -> Option<&str> {
        match self.lookup(shown) {
            Lookup::One(id) => Some(id),
            _ => None,
        }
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
