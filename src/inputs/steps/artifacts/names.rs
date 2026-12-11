//! An artifact's name as the literal names it may take (#579): each `${{ matrix.<key> }}` put in
//! from each combination GitHub runs the job with, and an expression that's the same in every
//! job of a run (`${{ github.sha }}`) left as text. Any other expression (`env`, `inputs`,
//! `strategy`, a matrix value cigen doesn't know) may differ between jobs, so the name is unknown.

use crate::schema::Job;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_yaml::Mapping;
use std::collections::BTreeMap;

/// One combination of a job's matrix values, by key.
pub(super) type Combination = BTreeMap<String, String>;

/// The most combinations cigen expands a name with.
const MOST_COMBINATIONS: usize = 256;

/// Expressions with one value for the whole run, put in one spelling.
static RUN_WIDE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\$\{\{\s*(github\.(?:sha|run_id|run_number|run_attempt))\s*\}\}")
        .expect("a valid regex")
});

static MATRIX: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\$\{\{\s*matrix\.([A-Za-z0-9_-]+)\s*\}\}").expect("a valid regex"));

/// The combinations GitHub runs `job`'s matrix with: one empty combination for a job with no
/// matrix. `None` when cigen can't know them: a cigen `matrix:`, an expression, a value that
/// isn't a plain word, or more than [`MOST_COMBINATIONS`].
pub(super) fn combinations(job: &Job) -> Option<Vec<Combination>> {
    if job.matrix.is_some() {
        return None;
    }
    let matrix = (job.github.as_ref())
        .and_then(|block| block.get("strategy"))
        .and_then(|strategy| strategy.get("matrix"));
    let Some(matrix) = matrix else {
        return Some(vec![Combination::new()]);
    };
    expand(matrix.as_mapping()?)
}

/// The names another job's upload of `name` may take (#579 review): [`expanded`], but `None`
/// when the name holds a command's parameter, or uses a matrix value and that matrix has an `include` or `exclude`, or a value
/// that isn't a YAML string, since GitHub compares and renders those by rules cigen doesn't
/// model (a float `1.0` names `-1`, `0x10` equals `16`, `"1"` doesn't equal `"1.0"`).
pub(super) fn outside_expanded(name: &str, job: &Job) -> Option<Vec<String>> {
    // A command's parameter (`<< parameters.name >>`) is put in per call, which the upload's
    // step, read from the command, doesn't show: the name may be any.
    if name.contains("<<") {
        return None;
    }
    // A name with no matrix value is the same in every instance, whatever the matrix (a cigen
    // `matrix:` job's `test-logs`, Mastodon's `test-search`).
    if !MATRIX.is_match(name) {
        return expanded(name, None);
    }
    let matrix = (job.github.as_ref())
        .and_then(|block| block.get("strategy"))
        .and_then(|strategy| strategy.get("matrix"));
    if let Some(matrix) = matrix {
        let matrix = matrix.as_mapping()?;
        // `include` and `exclude` hold mappings, never strings, so they're caught too.
        let exact = matrix.values().all(|values| {
            (values.as_sequence())
                .is_some_and(|values| values.iter().all(serde_yaml::Value::is_string))
        });
        if !exact {
            return None;
        }
    }
    let combinations = combinations(job)?;
    // A key some combination lacks reads as empty there, by rules cigen doesn't rely on here.
    let complete = MATRIX.captures_iter(name).all(|found| {
        let key = found[1].to_lowercase();
        combinations
            .iter()
            .all(|combination| combination.contains_key(&key))
    });
    if !complete {
        return None;
    }
    expanded(name, Some(&combinations))
}

/// GitHub's expansion: every combination of the keys' lists, less each one an `exclude` entry
/// matches, then each `include` entry added to every original combination whose original values
/// it doesn't change (replacing a value an earlier entry added), or run as a combination of its
/// own, holding only its own keys, when it fits none.
fn expand(matrix: &Mapping) -> Option<Vec<Combination>> {
    let mut lists: Vec<(String, Vec<String>)> = Vec::new();
    for (key, values) in matrix {
        let key = key.as_str()?;
        if matches!(key, "include" | "exclude") {
            continue;
        }
        let values = values.as_sequence()?;
        let values: Option<Vec<String>> = values.iter().map(super::super::matrix::plain).collect();
        // GitHub matches matrix keys without case: two that differ only in case aren't modelled.
        let key = key.to_lowercase();
        if lists.iter().any(|(known, _)| *known == key) {
            return None;
        }
        lists.push((key, values?));
    }
    let mut combinations = vec![Combination::new()];
    for (key, values) in &lists {
        combinations = (combinations.iter())
            .flat_map(|combination| {
                values.iter().map(move |value| {
                    let mut combination = combination.clone();
                    combination.insert(key.clone(), value.clone());
                    combination
                })
            })
            .collect();
        if combinations.len() > MOST_COMBINATIONS {
            return None;
        }
    }
    if lists.is_empty() {
        combinations.clear();
    }
    for entry in entries(matrix, "exclude")? {
        combinations.retain(|combination| !matches(combination, &entry));
    }
    let original: Vec<&String> = lists.iter().map(|(key, _)| key).collect();
    let originals = combinations.len();
    for entry in entries(matrix, "include")? {
        let mut fits = false;
        for combination in &mut combinations[..originals] {
            let keeps = (entry.iter())
                .filter(|(key, _)| original.contains(key))
                .all(|(key, value)| combination.get(key).is_some_and(|own| loose(own, value)));
            if keeps {
                combination.extend(entry.clone());
                fits = true;
            }
        }
        if !fits {
            combinations.push(entry);
        }
        if combinations.len() > MOST_COMBINATIONS {
            return None;
        }
    }
    Some(combinations)
}

/// The entries of the matrix's `include` or `exclude` list, each a combination of plain values.
fn entries(matrix: &Mapping, list: &str) -> Option<Vec<Combination>> {
    let Some(entries) = matrix.get(list) else {
        return Some(Vec::new());
    };
    (entries.as_sequence()?.iter())
        .map(|entry| {
            let entry = entry.as_mapping()?;
            let combination: Combination = (entry.iter())
                .map(|(key, value)| {
                    Some((
                        key.as_str()?.to_lowercase(),
                        super::super::matrix::plain(value)?,
                    ))
                })
                .collect::<Option<_>>()?;
            // Two keys differing only in case are two checks on GitHub: not modelled.
            (combination.len() == entry.len()).then_some(combination)
        })
        .collect()
}

/// Whether `combination` holds every value of `entry`.
fn matches(combination: &Combination, entry: &Combination) -> bool {
    (entry.iter()).all(|(key, value)| combination.get(key).is_some_and(|own| loose(own, value)))
}

/// GitHub's `==` on matrix values (#579 review): strings compare without case, and a string and
/// a number or a boolean as numbers (`true` is 1). cigen holds every value as text, so `1` and
/// `'1.0'` count as equal too.
fn loose(a: &str, b: &str) -> bool {
    let number = |text: &str| match text.trim() {
        "true" => Some(1.0),
        "false" => Some(0.0),
        text => text.parse::<f64>().ok(),
    };
    a.to_lowercase() == b.to_lowercase() || number(a).is_some_and(|a| number(b) == Some(a))
}

/// The literal names `name` takes in `combinations` (`None`: they aren't known), each run-wide
/// expression in one spelling. Keys match without case, and a key a combination doesn't set
/// reads as empty, as on GitHub.
/// `None` when it holds any other expression.
pub(super) fn expanded(name: &str, combinations: Option<&[Combination]>) -> Option<Vec<String>> {
    let name = RUN_WIDE.replace_all(name.trim(), "$${{ $1 }}").into_owned();
    let mut names: Vec<String> = if MATRIX.is_match(&name) {
        (combinations?.iter())
            .map(|combination| {
                MATRIX
                    .replace_all(&name, |found: &regex::Captures| {
                        (combination.get(&found[1].to_lowercase()))
                            .cloned()
                            .unwrap_or_default()
                    })
                    .into_owned()
            })
            .collect()
    } else {
        vec![name]
    };
    names.sort();
    names.dedup();
    let literal = names
        .iter()
        .all(|name| !RUN_WIDE.replace_all(name, "").contains("${{"));
    literal.then_some(names)
}

#[cfg(test)]
mod tests;
