//! The job-level `if` the planner writes for the jobs it touches, and what it reads from a job's
//! own `if`.
use anyhow::{Result, bail};
use serde_yaml::Value;

const STATUS_FUNCTIONS: [&str; 4] = ["success", "failure", "always", "cancelled"];

/// The expression of a job's own `if` (`${{ }}` removed), or `None` when it has none.
pub(super) fn own_condition(job_id: &str, value: Option<&Value>) -> Result<Option<String>> {
    Ok(match value {
        None => None,
        Some(Value::String(expression)) => Some(unwrap_expression(expression).to_string()),
        Some(Value::Bool(value)) => Some(value.to_string()),
        Some(other) => bail!("job '{job_id}': `if` must be an expression, found {other:?}"),
    })
}

/// The `if` a job's config sets, parsed from its passed-through YAML.
pub(super) fn configured_condition(
    job: &cigen::plugin::protocol::JobDefinition,
) -> Result<Option<String>> {
    let value = job
        .extra
        .get("if")
        .map(|yaml| crate::yaml::parse_yaml_value(yaml));
    own_condition(&job.id, value.as_ref())
}

/// Whether `expression` calls `success()`, `failure()`, `always()` or `cancelled()`, which turns
/// off GitHub's implicit `success()`: the job then decides for itself what its needs' results
/// mean. Text inside string literals doesn't count.
pub(super) fn uses_status_function(expression: &str) -> bool {
    let mut code = String::new();
    let mut in_string = false;
    for c in expression.chars() {
        if c == '\'' {
            in_string = !in_string;
            code.push(' ');
        } else {
            code.push(if in_string { ' ' } else { c });
        }
    }
    // Function names are case-insensitive.
    let code = code.to_ascii_lowercase();
    let bytes = code.as_bytes();
    STATUS_FUNCTIONS.iter().any(|name| {
        code.match_indices(name).any(|(start, _)| {
            let before = start
                .checked_sub(1)
                .map(|index| bytes[index] as char)
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
            let after = code[start + name.len()..].trim_start();
            before.is_none() && after.starts_with('(')
        })
    })
}

/// The expression inside `${{ }}`, or the text itself when it isn't wrapped.
pub(super) fn unwrap_expression(expression: &str) -> &str {
    let trimmed = expression.trim();
    trimmed
        .strip_prefix("${{")
        .and_then(|rest| rest.strip_suffix("}}"))
        .map(str::trim)
        .unwrap_or(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_status_function_calls_but_not_lookalikes() {
        for expression in [
            "always()",
            "failure() && github.ref == 'refs/heads/main'",
            "!cancelled()",
            "success ()",
            "github.event_name == 'push' || ALWAYS()",
        ] {
            assert!(uses_status_function(expression), "{expression}");
        }
        for expression in [
            "github.ref == 'refs/heads/main'",
            "contains(github.event.head_commit.message, 'always()')",
            "steps.always.outputs.x == 'y'",
            "needs.my_failure.result == 'success'",
            "inputs.success",
        ] {
            assert!(!uses_status_function(expression), "{expression}");
        }
    }
}
