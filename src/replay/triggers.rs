//! Which workflows run on every push to the replayed branch. Replay models pushes to one branch,
//! so a workflow GitHub's own trigger filters would hold back (path filters, tags only, other
//! branches, no `push` at all) is left out: counting its commits as cigen skips would credit
//! cigen with what GitHub's filter saved. `--workflow` puts a workflow back in.

use crate::schema::CigenConfig;
use cigen_filterpattern::Patterns;
use serde_yaml::{Mapping, Value};

/// Why `workflow` doesn't run on every push to `branch`, or `None` if it does. Its `on` is the
/// workflow's `github:` block's, else the top-level `github:` block's, else the GitHub
/// provider's default (pushes to `main`, pull requests and merge queues).
pub fn left_out(config: &CigenConfig, workflow: &str, branch: Option<&str>) -> Option<String> {
    let on = config
        .workflows
        .get(workflow)
        .and_then(|w| w.github.as_ref())
        .and_then(|block| block.get("on"))
        .or_else(|| config.github.as_ref().and_then(|block| block.get("on")));
    let push = match on {
        None => {
            let default = [config.default_branch().to_string()];
            return branch_filter(&default, &[], branch, "the default trigger");
        }
        Some(on) => push_trigger(on),
    };
    let push = match push {
        None => return Some("it doesn't run on `push`".to_string()),
        Some(push) => push,
    };
    if push.contains_key("paths") || push.contains_key("paths-ignore") {
        return Some("its `push` trigger has path filters".to_string());
    }
    let list = |key: &str| strings(push.get(key));
    let (branches, ignore) = (list("branches"), list("branches-ignore"));
    let tags = push.contains_key("tags") || push.contains_key("tags-ignore");
    if branches.is_empty() && ignore.is_empty() {
        return tags.then(|| "it runs on tags only".to_string());
    }
    branch_filter(&branches, &ignore, branch, "its `push` trigger")
}

/// The `push` trigger's settings, if `on` has one: `on: push`, `on: [push, ...]` or
/// `on: { push: ... }`.
fn push_trigger(on: &Value) -> Option<Mapping> {
    match on {
        Value::String(event) => (event == "push").then(Mapping::new),
        Value::Sequence(events) => events
            .iter()
            .any(|event| event.as_str() == Some("push"))
            .then(Mapping::new),
        Value::Mapping(events) => match events.get("push")? {
            Value::Mapping(settings) => Some(settings.clone()),
            _ => Some(Mapping::new()),
        },
        _ => None,
    }
}

fn strings(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Sequence(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        Some(Value::String(item)) => vec![item.clone()],
        _ => Vec::new(),
    }
}

fn branch_filter(
    branches: &[String],
    ignore: &[String],
    branch: Option<&str>,
    what: &str,
) -> Option<String> {
    let Some(branch) = branch else {
        return Some(format!(
            "{what} filters branches, and the replayed branch isn't known (a detached HEAD or a \
             range that doesn't end at a branch)"
        ));
    };
    let (patterns, ignoring) = if branches.is_empty() {
        (ignore, true)
    } else {
        (branches, false)
    };
    let matched = match Patterns::parse(patterns.iter().map(String::as_str)) {
        Ok(patterns) => patterns.is_match(branch),
        Err(problem) => {
            return Some(format!(
                "{what} has a branch filter GitHub refuses: {problem}"
            ));
        }
    };
    (matched == ignoring).then(|| {
        let filter = if ignoring {
            format!("ignores {}", ignore.join(", "))
        } else {
            format!("runs on {}", branches.join(", "))
        };
        format!("{what} {filter}, not `{branch}`")
    })
}

#[cfg(test)]
mod tests {
    use super::left_out;
    use crate::schema::CigenConfig;

    fn config(on: &str) -> CigenConfig {
        let mut config = CigenConfig::default();
        let workflow = format!("github:\n  on: {on}\n");
        config.workflows.insert(
            "ci".into(),
            serde_yaml::from_str(&workflow).expect("a workflow config"),
        );
        config
    }

    fn reason(on: &str, branch: &str) -> Option<String> {
        left_out(&config(on), "ci", Some(branch))
    }

    /// With no `on:`, the default trigger runs on pushes to the default branch (#1087).
    #[test]
    fn the_default_trigger_follows_the_default_branch() {
        let mut config = CigenConfig::default();
        config
            .workflows
            .insert("ci".into(), serde_yaml::from_str("{}").expect("a workflow"));
        assert_eq!(left_out(&config, "ci", Some("main")), None);
        assert!(left_out(&config, "ci", Some("master")).is_some());
        config.default_branch = Some("master".into());
        assert_eq!(left_out(&config, "ci", Some("master")), None);
        assert!(left_out(&config, "ci", Some("main")).is_some());
    }

    #[test]
    fn a_push_to_the_branch_runs() {
        assert_eq!(reason("push", "main"), None);
        assert_eq!(reason("[push, pull_request]", "main"), None);
        assert_eq!(reason("{ push: { branches: [main] } }", "main"), None);
        assert_eq!(
            reason("{ push: { branches: ['release/**'] } }", "release/v1/x"),
            None
        );
    }

    #[test]
    fn filtered_workflows_are_left_out() {
        for (on, expected) in [
            ("{ pull_request: {} }", "doesn't run on `push`"),
            ("{ push: { paths: ['docs/**'] } }", "path filters"),
            ("{ push: { paths-ignore: ['*.md'] } }", "path filters"),
            ("{ push: { tags: ['v*'] } }", "tags only"),
            (
                "{ push: { branches: [develop] } }",
                "runs on develop, not `main`",
            ),
            ("{ push: { branches-ignore: [main] } }", "ignores main"),
            ("{ push: { branches: ['*', '!main'] } }", "not `main`"),
            (
                "{ push: { branches: ['release/*'] } }",
                "not `release/v1/x`",
            ),
        ] {
            let branch = if on.contains("release") {
                "release/v1/x"
            } else {
                "main"
            };
            let found = reason(on, branch).unwrap_or_else(|| panic!("`{on}` should be left out"));
            assert!(found.contains(expected), "`{on}`: {found}");
        }
    }

    #[test]
    fn the_default_trigger_is_pushes_to_main() {
        let config = CigenConfig::default();
        assert_eq!(left_out(&config, "ci", Some("main")), None);
        let found = left_out(&config, "ci", Some("master")).expect("left out");
        assert!(found.contains("default trigger"), "{found}");
    }

    #[test]
    fn the_top_level_block_applies_when_the_workflow_has_no_on() {
        let config = CigenConfig {
            github: Some(serde_yaml::from_str("on: { push: { branches: [master] } }").unwrap()),
            ..CigenConfig::default()
        };
        assert_eq!(left_out(&config, "ci", Some("master")), None);
    }

    #[test]
    fn a_branch_filter_with_an_unknown_branch_is_left_out() {
        let found = left_out(&config("{ push: { branches: [main] } }"), "ci", None);
        assert!(found.unwrap().contains("isn't known"));
    }
}
