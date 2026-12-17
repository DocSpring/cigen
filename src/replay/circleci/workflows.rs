//! Which jobs CircleCI runs from a continued config on a push: the entries of each workflow whose
//! `when` holds (and `unless` doesn't), and whose `filters` take the branch. Approvals, cigen's
//! gates (`cigen_gate*`) and recorders (`cigen_record_*`) aren't jobs of the project's own and
//! aren't counted. A condition replay can't evaluate is an error: the caller counts every job of
//! that config as ran.

use super::Push;
use regex::Regex;
use serde_yaml::Value;
use std::collections::BTreeSet;

/// The jobs a push runs from `text`, by the name each entry runs as.
pub(super) fn running(text: &str, push: &Push) -> Result<BTreeSet<String>, String> {
    let root: Value =
        serde_yaml::from_str(text).map_err(|e| format!("parsing the continued config: {e}"))?;
    let Some(workflows) = root.get("workflows").and_then(Value::as_mapping) else {
        return Ok(BTreeSet::new());
    };
    let mut jobs = BTreeSet::new();
    for (name, workflow) in workflows {
        // `version: 2` sits beside the workflows in older configs.
        if !workflow.is_mapping() {
            continue;
        }
        let name = name.as_str().unwrap_or_default();
        let runs = match (workflow.get("when"), workflow.get("unless")) {
            (Some(when), _) => {
                condition(when, push).map_err(|e| format!("workflow `{name}`'s `when`: {e}"))?
            }
            (None, Some(unless)) => !condition(unless, push)
                .map_err(|e| format!("workflow `{name}`'s `unless`: {e}"))?,
            (None, None) => true,
        };
        if !runs {
            continue;
        }
        let entries = workflow.get("jobs").and_then(Value::as_sequence);
        for entry in entries.into_iter().flatten() {
            let (job, body) = match entry {
                Value::String(job) => (job.as_str(), None),
                Value::Mapping(map) if map.len() == 1 => {
                    let (job, body) = map.iter().next().expect("one entry");
                    (job.as_str().unwrap_or_default(), Some(body))
                }
                _ => return Err(format!("an entry of workflow `{name}` replay can't read")),
            };
            let named = body
                .and_then(|b| b.get("name"))
                .and_then(Value::as_str)
                .unwrap_or(job);
            if body
                .and_then(|b| b.get("type"))
                .and_then(Value::as_str)
                .is_some_and(|kind| kind == "approval")
                || named.starts_with("cigen_gate")
                || named.starts_with("cigen_record_")
            {
                continue;
            }
            if let Some(filters) = body.and_then(|b| b.get("filters"))
                && !takes(filters, push).map_err(|e| format!("`{named}`'s filters: {e}"))?
            {
                continue;
            }
            jobs.insert(named.to_string());
        }
    }
    Ok(jobs)
}

/// Whether an entry's `filters` take a push to `push.branch`.
fn takes(filters: &Value, push: &Push) -> Result<bool, String> {
    let Some(branches) = filters.get("branches") else {
        // Only `tags`: a branch push runs it unless `tags.only` is all it has.
        return Ok(filters
            .get("tags")
            .is_none_or(|tags| tags.get("only").is_none()));
    };
    let matches = |patterns: &Value| -> Result<bool, String> {
        let patterns: Vec<&str> = match patterns {
            Value::String(one) => vec![one.as_str()],
            Value::Sequence(many) => many.iter().filter_map(Value::as_str).collect(),
            _ => return Err("a branch filter replay can't read".into()),
        };
        for pattern in patterns {
            let hit = match pattern.strip_prefix('/').and_then(|p| p.strip_suffix('/')) {
                Some(regex) => Regex::new(&format!("^(?:{regex})$"))
                    .map_err(|e| format!("`{pattern}`: {e}"))?
                    .is_match(&push.branch),
                None => pattern == push.branch,
            };
            if hit {
                return Ok(true);
            }
        }
        Ok(false)
    };
    if let Some(only) = branches.get("only") {
        return matches(only);
    }
    if let Some(ignore) = branches.get("ignore") {
        return Ok(!matches(ignore)?);
    }
    Ok(true)
}

/// A CircleCI logic statement's value on this push.
fn condition(value: &Value, push: &Push) -> Result<bool, String> {
    match value {
        Value::Bool(b) => Ok(*b),
        Value::Null => Ok(false),
        Value::Number(n) => Ok(n.as_f64().is_some_and(|n| n != 0.0)),
        Value::String(text) => {
            let text = push.substitute(text)?;
            Ok(!matches!(text.trim(), "" | "false" | "0"))
        }
        Value::Mapping(map) if map.len() == 1 => {
            let (key, arg) = map.iter().next().expect("one entry");
            let list = || arg.as_sequence().ok_or("expected a list".to_string());
            match key.as_str().unwrap_or_default() {
                "and" => {
                    for item in list()? {
                        if !condition(item, push)? {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                }
                "or" => {
                    for item in list()? {
                        if condition(item, push)? {
                            return Ok(true);
                        }
                    }
                    Ok(false)
                }
                "not" => Ok(!condition(arg, push)?),
                "equal" => {
                    let values = list()?
                        .iter()
                        .map(|item| scalar(item, push))
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok(values.windows(2).all(|pair| pair[0] == pair[1]))
                }
                "matches" => {
                    let pattern = arg.get("pattern").map(|v| scalar(v, push)).transpose()?;
                    let value = arg.get("value").map(|v| scalar(v, push)).transpose()?;
                    let (Some(pattern), Some(value)) = (pattern, value) else {
                        return Err("`matches` needs `pattern` and `value`".into());
                    };
                    let regex = Regex::new(&format!("^(?:{pattern})$"))
                        .map_err(|e| format!("`{pattern}`: {e}"))?;
                    Ok(regex.is_match(&value))
                }
                other => Err(format!("`{other}` isn't a statement replay can evaluate")),
            }
        }
        _ => Err("a statement replay can't evaluate".into()),
    }
}

/// A scalar's text on this push, as CircleCI compares it.
fn scalar(value: &Value, push: &Push) -> Result<String, String> {
    match value {
        Value::Bool(b) => Ok(b.to_string()),
        Value::Number(n) => Ok(n.to_string()),
        Value::Null => Ok(String::new()),
        Value::String(text) => push.substitute(text),
        _ => Err("a value replay can't compare".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::push::Push;
    use super::running;
    use std::collections::BTreeMap;

    fn push(branch: &str) -> Push {
        Push {
            branch: branch.to_string(),
            parameters: BTreeMap::from([("nightly".to_string(), "false".to_string())]),
        }
    }

    const CONFIG: &str = r#"
workflows:
  version: 2
  ci:
    jobs:
      - build
      - lint: { name: lint_ruby }
      - hold: { type: approval, requires: [build] }
      - deploy: { requires: [hold], filters: { branches: { only: main } } }
      - preview: { filters: { branches: { ignore: [main, '/release-.*/'] } } }
      - cigen_gate: { requires: [build] }
      - cigen_record_build: { requires: [build] }
  nightly:
    when: { equal: [true, << pipeline.parameters.nightly >>] }
    jobs: [ big ]
  not_nightly:
    when: { not: << pipeline.parameters.nightly >> }
    jobs: [ small ]
"#;

    #[test]
    fn a_push_runs_the_entries_its_conditions_and_filters_take() {
        let on_main: Vec<_> = running(CONFIG, &push("main"))
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(on_main, ["build", "deploy", "lint_ruby", "small"]);
        let on_branch: Vec<_> = running(CONFIG, &push("feature"))
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(on_branch, ["build", "lint_ruby", "preview", "small"]);
        let release: Vec<_> = running(CONFIG, &push("release-2"))
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(release, ["build", "lint_ruby", "small"]);
    }

    #[test]
    fn a_value_replay_doesnt_know_is_an_error() {
        let config = "workflows:\n  w:\n    when: << pipeline.schedule.name >>\n    jobs: [a]\n";
        assert!(running(config, &push("main")).is_err());
    }
}
