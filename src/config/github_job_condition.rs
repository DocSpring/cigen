//! A job's `triggers:` on GitHub Actions (#833), as the expression its `if:` starts with: true
//! in exactly the runs of its workflow the triggers name, from the run's own facts (the event,
//! the ref or base branch, the schedule's cron). GitHub's `if:` has no glob matching, so branch
//! and tag patterns are those an expression can test exactly: `**`, a plain name,
//! `<prefix>/**` and, where the run has the short name, `<stem>*` with no `/` in the stem, each
//! perhaps negated with `!`. A merge group gives only its full base ref, so `pull_requests`
//! can't use `<stem>*`. A schedule is told apart by its cron, so a cron two of the workflow's
//! schedules share can't be named on its own. GitHub compares strings in expressions without
//! regard to case, so a name differing from a pattern only in case counts as a match.

/// Where an expression finds the name a pattern is matched against.
struct Name {
    /// The full value, the name after `prefix`: `github.ref`.
    full: &'static str,
    prefix: &'static str,
    /// The name alone, when the run has it: `github.ref_name`.
    short: Option<&'static str>,
}

const BRANCH: Name = Name {
    full: "github.ref",
    prefix: "refs/heads/",
    short: Some("github.ref_name"),
};
const TAG: Name = Name {
    full: "github.ref",
    prefix: "refs/tags/",
    short: Some("github.ref_name"),
};
const BASE: Name = Name {
    full: "github.base_ref",
    prefix: "",
    short: Some("github.base_ref"),
};
const QUEUE_BASE: Name = Name {
    full: "github.event.merge_group.base_ref",
    prefix: "refs/heads/",
    short: None,
};

use crate::schema::{JobTriggers, PullRequests, Triggers};

/// The job's condition, or why GitHub can't express it: `(key, message, fix)`.
pub fn condition(
    triggers: &JobTriggers,
    workflow: &Triggers,
) -> Result<String, (&'static str, String, String)> {
    let mut kinds = Vec::new();
    if let Some(patterns) = &triggers.pushes {
        let matched = matches(patterns, &BRANCH).map_err(|e| ("pushes", e.0, e.1))?;
        kinds.push(all(&[
            "github.event_name == 'push'".to_string(),
            "startsWith(github.ref, 'refs/heads/')".to_string(),
            matched,
        ]));
    }
    if let Some(patterns) = &triggers.tags {
        let matched = matches(patterns, &TAG).map_err(|e| ("tags", e.0, e.1))?;
        kinds.push(all(&[
            "github.event_name == 'push'".to_string(),
            "startsWith(github.ref, 'refs/tags/')".to_string(),
            matched,
        ]));
    }
    match &triggers.pull_requests {
        None | Some(PullRequests::Any(false)) => {}
        // cigen's `pull_requests` runs in a merge queue too (`merge_group`).
        Some(PullRequests::Any(true)) => kinds.push(
            "(github.event_name == 'pull_request' || github.event_name == 'merge_group')"
                .to_string(),
        ),
        Some(PullRequests::Bases(patterns)) => {
            let pull = matches(patterns, &BASE).map_err(|e| ("pull_requests", e.0, e.1))?;
            let queue = matches(patterns, &QUEUE_BASE).map_err(|e| ("pull_requests", e.0, e.1))?;
            kinds.push(format!(
                "({} || {})",
                all(&["github.event_name == 'pull_request'".to_string(), pull]),
                all(&["github.event_name == 'merge_group'".to_string(), queue]),
            ));
        }
    }
    if !triggers.schedules.is_empty() {
        let mut crons = Vec::new();
        for name in &triggers.schedules {
            let Some(schedule) = workflow.schedules.iter().find(|s| &s.name == name) else {
                // `job_triggers::narrows` refuses it.
                continue;
            };
            if let Some(other) = (workflow.schedules.iter()).find(|other| {
                other.cron == schedule.cron && !triggers.schedules.contains(&other.name)
            }) {
                return Err((
                    "schedules",
                    format!(
                        "schedule `{name}` has the same cron as `{}` (`{}`), and GitHub Actions tells a workflow's schedules apart only by their cron",
                        other.name, schedule.cron
                    ),
                    format!("Name both schedules, or give `{name}` a cron of its own."),
                ));
            }
            if !crons.contains(&schedule.cron) {
                crons.push(schedule.cron.clone());
            }
        }
        let every = workflow.schedules.iter().all(|s| crons.contains(&s.cron));
        let which = if every {
            "true".to_string()
        } else {
            any(&(crons.iter())
                .map(|cron| format!("github.event.schedule == {}", literal(cron)))
                .collect::<Vec<_>>())
        };
        kinds.push(all(&["github.event_name == 'schedule'".to_string(), which]));
    }
    if triggers.manual {
        kinds.push("github.event_name == 'workflow_dispatch'".to_string());
    }
    Ok(any(&kinds))
}

/// Whether the run's `name` is one the patterns take: the last pattern it matches decides, as
/// in GitHub's own filters.
fn matches(patterns: &[String], name: &Name) -> Result<String, (String, String)> {
    let mut taken = "false".to_string();
    for pattern in patterns {
        let (negated, body) = match pattern.strip_prefix('!') {
            Some(body) => (true, body),
            None => (false, pattern.as_str()),
        };
        let test = test(body, name).ok_or_else(|| {
            (
                format!("GitHub Actions can't test `{pattern}` in a job's `if:`: its expressions have no glob matching"),
                "Use `**`, a plain name, `<prefix>/**` or (in `pushes` and `tags`) `<stem>*` with no `/` in the stem, each perhaps with `!` in front.".to_string(),
            )
        })?;
        taken = match (negated, taken.as_str()) {
            (false, "false") => test,
            (false, _) if test == "true" => "true".to_string(),
            (false, _) => format!("({taken} || {test})"),
            (true, "false") => "false".to_string(),
            (true, _) if test == "true" => "false".to_string(),
            (true, "true") => format!("!{}", group(&test)),
            (true, _) => format!("({taken} && !{})", group(&test)),
        };
    }
    Ok(taken)
}

/// The test for one pattern, or `None` when an expression can't make it exactly.
fn test(pattern: &str, name: &Name) -> Option<String> {
    let Name {
        full,
        prefix,
        short,
    } = name;
    if pattern == "**" {
        return Some("true".to_string());
    }
    if let Some(stem) = pattern.strip_suffix("/**") {
        let stem = plain(stem)?;
        return Some(format!(
            "startsWith({full}, {})",
            literal(&format!("{prefix}{stem}/"))
        ));
    }
    // `*` takes any name without a `/`.
    if let Some(stem) = pattern.strip_suffix('*') {
        let short = (*short)?;
        let no_slash = format!("!contains({short}, '/')");
        if stem.is_empty() {
            return Some(no_slash);
        }
        let stem = plain(stem).filter(|stem| !stem.contains('/'))?;
        return Some(format!(
            "(startsWith({short}, {}) && {no_slash})",
            literal(&stem)
        ));
    }
    let plain = plain(pattern)?;
    Some(format!(
        "{full} == {}",
        literal(&format!("{prefix}{plain}"))
    ))
}

/// The name a pattern without wildcards takes, with `\` escapes undone.
fn plain(pattern: &str) -> Option<String> {
    let mut name = String::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => name.push(chars.next()?),
            '*' | '?' | '+' | '[' | ']' | '!' => return None,
            c => name.push(c),
        }
    }
    (!name.is_empty()).then_some(name)
}

/// A string literal in GitHub's expressions: single quotes, a quote doubled.
fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

fn group(expression: &str) -> String {
    if expression.starts_with('(') || !expression.contains(' ') {
        expression.to_string()
    } else {
        format!("({expression})")
    }
}

fn all(parts: &[String]) -> String {
    let parts: Vec<&String> = parts.iter().filter(|p| p.as_str() != "true").collect();
    match parts.as_slice() {
        [] => "true".to_string(),
        [one] => one.to_string(),
        _ => format!(
            "({})",
            parts
                .iter()
                .map(|p| p.as_str())
                .collect::<Vec<_>>()
                .join(" && ")
        ),
    }
}

fn any(parts: &[String]) -> String {
    match parts {
        [] => "false".to_string(),
        [one] => one.clone(),
        _ => format!("({})", parts.join(" || ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(patterns: &[&str]) -> Vec<String> {
        patterns.iter().map(|p| p.to_string()).collect()
    }

    const R: Name = Name {
        full: "r",
        prefix: "refs/heads/",
        short: Some("n"),
    };

    #[test]
    fn the_last_pattern_a_name_matches_decides() {
        assert_eq!(matches(&list(&["**"]), &R).unwrap(), "true");
        assert_eq!(
            matches(&list(&["**", "!main"]), &R).unwrap(),
            "!(r == 'refs/heads/main')"
        );
        assert_eq!(
            matches(&list(&["release/**", "!release/old", "main"]), &R).unwrap(),
            "((startsWith(r, 'refs/heads/release/') && !(r == 'refs/heads/release/old')) || r == 'refs/heads/main')"
        );
        assert_eq!(matches(&list(&["!main"]), &R).unwrap(), "false");
        assert_eq!(
            matches(&list(&["v*"]), &R).unwrap(),
            "(startsWith(n, 'v') && !contains(n, '/'))"
        );
        assert_eq!(matches(&list(&["*"]), &R).unwrap(), "!contains(n, '/')");
    }

    #[test]
    fn a_pattern_an_expression_cant_test_is_refused() {
        for pattern in ["release-*-rc", "v?", "a/**/b", "[ab]", "release/*", "**x"] {
            assert!(matches(&list(&[pattern]), &R).is_err(), "{pattern}");
        }
        let queue = Name { short: None, ..R };
        assert!(matches(&list(&["v*"]), &queue).is_err());
        assert_eq!(
            matches(&list(&["it\\'s"]), &R).unwrap(),
            "r == 'refs/heads/it''s'"
        );
    }
}
