//! A `gate_name` that another check of the repository could report under. Run on the config as
//! the GitHub provider receives it (`orchestrator::after_checks`), where each job's key is the id
//! it's generated as: a staged job (`check/lint` as `lint` or `check_lint`), each instance of a
//! cigen `matrix:` (`test-a`) and a module's jobs. A job reports its check under its `name:`, else
//! its id; a GitHub matrix (`strategy: { matrix }`) reports one check per entry, `<name> (<values>)`
//! (a name that uses `${{ }}` is filled in instead); a `when_skipped` stand-in reports
//! `<name> (skipped)`. A name with `${{ }}` matches anything where the expression stands.
//! Required checks match by name across every workflow, so every workflow's jobs count.

use super::{RESERVED, error, folded, gate_names};
use crate::config::error::ConfigError;
use crate::schema::{CigenConfig, Job};
use regex::Regex;

/// A check name a job may report under, as a matcher.
enum Check {
    /// This name, exactly.
    Exact(String),
    /// Any name that starts with this (a GitHub matrix's `<name> (`).
    Prefix(String),
    /// Any name the pattern matches (a name with `${{ }}` in it).
    Pattern(Regex),
    /// Any name that reads as this number (`name: 1e3`: GitHub shows "1000", and "1000.0" names
    /// the same number).
    Number(f64),
}

impl Check {
    fn matches(&self, name: &str) -> bool {
        match self {
            Self::Exact(exact) => name == exact,
            Self::Prefix(prefix) => name.starts_with(prefix.as_str()),
            Self::Pattern(pattern) => pattern.is_match(name),
            Self::Number(number) => name
                .trim()
                .parse::<f64>()
                .is_ok_and(|parsed| parsed == *number),
        }
    }
}

/// A name as written, as a matcher: `${{ … }}` stands for any text.
fn named(name: &str) -> Check {
    let name = folded(name);
    if !name.contains("${{") {
        return Check::Exact(name);
    }
    let mut pattern = String::from("^");
    let mut rest = name.as_str();
    while let Some(start) = rest.find("${{") {
        pattern.push_str(&regex::escape(&rest[..start]));
        pattern.push_str(".*");
        rest = match rest[start..].find("}}") {
            Some(end) => &rest[start + end + 2..],
            None => "",
        };
    }
    pattern.push_str(&regex::escape(rest));
    pattern.push('$');
    Regex::new(&pattern).map_or(Check::Prefix(String::new()), Check::Pattern)
}

/// A number as GitHub's runner writes a job's `name:` (.NET's general format): a whole number
/// without a fraction, anything else as written.
fn shown_number(number: f64) -> String {
    if number.is_finite() && number.fract() == 0.0 && number.abs() < 1e15 {
        format!("{}", number as i64)
    } else {
        number.to_string()
    }
}

/// The check names job `id` may report under, each with what it is, for the message.
fn checks(id: &str, job: &Job) -> Vec<(Check, String)> {
    let github = job.github.as_ref();
    // GitHub reads `name: 2024` or `name: true` as text: a number as .NET writes it (`1.0` as
    // "1", `1e3` as "1000").
    let number = github
        .and_then(|github| github.get("name"))
        .and_then(serde_yaml::Value::as_f64);
    let name = github
        .and_then(|github| github.get("name"))
        .and_then(|value| match value {
            serde_yaml::Value::String(text) => Some(text.clone()),
            serde_yaml::Value::Number(_) => number.map(shown_number),
            serde_yaml::Value::Bool(flag) => Some(flag.to_string()),
            _ => None,
        });
    let name = name.as_deref();
    let matrix = github
        .and_then(|github| github.get("strategy"))
        .and_then(|strategy| strategy.get("matrix"))
        .is_some();
    let shown = name.unwrap_or(id);
    let mut found = vec![(named(id), format!("job id `{id}`"))];
    if let Some(name) = name {
        found.push((named(name), format!("`name: {name}`")));
    }
    if let Some(number) = number {
        found.push((
            Check::Number(number),
            format!("`name: {}`", shown_number(number)),
        ));
    }
    if matrix {
        found.push((
            Check::Prefix(format!("{} (", folded(shown))),
            format!("its GitHub matrix's checks, `{shown} (…)`"),
        ));
    }
    if job.when_skipped.is_some()
        && let Some(name) = name
    {
        found.push((
            named(&format!("{name} (skipped)")),
            format!("its stand-in's check, `{name} (skipped)`"),
        ));
    }
    found
}

/// Each `gate_name` some job of the config, in any workflow, may report a check under.
pub fn collisions(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (workflow, gate_name) in gate_names(config) {
        let wanted = folded(gate_name);
        if wanted.is_empty() || wanted.starts_with(RESERVED) || gate_name.contains("${{") {
            // `check` refuses these already.
            continue;
        }
        let clash = config.jobs.iter().find_map(|(id, job)| {
            checks(id, job)
                .into_iter()
                .find(|(check, _)| check.matches(&wanted))
                .map(|(_, what)| (id, job, what))
        });
        if let Some((id, job, what)) = clash {
            let place = job
                .workflow
                .as_deref()
                .filter(|other| *other != workflow)
                .map_or(String::new(), |other| format!(" in workflow `{other}`"));
            errors.push(error(
                workflow,
                format!("workflow `{workflow}`'s gate is named `{gate_name}`, which job `{id}`{place} can report a check under too ({what}): that check could pass a required check of this name in the gate's place"),
                &format!("Give the gate a name no job reports under, or rename job `{id}` (if it checked the other jobs' results, drop it: the gate does that)."),
            ));
        }
    }
    errors
}
