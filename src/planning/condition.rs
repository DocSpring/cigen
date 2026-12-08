//! What cigen reads from a GitHub job's own `if`: whether it decides for itself when it runs
//! (`failure()`, `always()`, `cancelled()`), and where its `success()` calls are. The GitHub
//! provider's planner writes job conditions from it, and `cigen plan` uses it to tell which
//! jobs the planner plans.
use anyhow::{Result, bail};
use serde_yaml::Value;

/// The expression of a job's own `if` (`${{ }}` removed), or `None` when it has none.
pub fn own_condition(job_id: &str, value: Option<&Value>) -> Result<Option<String>> {
    Ok(match value {
        None => None,
        Some(Value::String(expression)) => Some(unwrap_expression(expression).to_string()),
        Some(Value::Bool(value)) => Some(value.to_string()),
        Some(other) => bail!("job '{job_id}': `if` must be an expression, found {other:?}"),
    })
}

/// The `if` a job's config sets, parsed from its passed-through YAML.
pub fn configured_condition(
    job: &crate::plugin::protocol::JobDefinition,
) -> Result<Option<String>> {
    let value = job
        .extra
        .get("if")
        .map(|yaml| serde_yaml::from_str(yaml).unwrap_or_else(|_| Value::String(yaml.clone())));
    own_condition(&job.id, value.as_ref())
}

/// The status functions a job's `if` can call, and where each call is: `(name, start, end)`,
/// byte offsets into `expression`, the call including its `()`. Text inside string literals
/// doesn't count, and names are case-insensitive, as in GitHub's expressions.
pub(crate) fn status_calls(expression: &str) -> Vec<(&'static str, usize, usize)> {
    // Same byte offsets as `expression`, all ASCII: string literals and non-ASCII bytes
    // blanked, letters lowercased.
    let mut in_string = false;
    let code: String = expression
        .bytes()
        .map(|byte| {
            if byte == b'\'' {
                in_string = !in_string;
                ' '
            } else if in_string || !byte.is_ascii() {
                ' '
            } else {
                byte.to_ascii_lowercase() as char
            }
        })
        .collect();
    let bytes = code.as_bytes();
    let mut calls = Vec::new();
    for name in ["success", "failure", "always", "cancelled"] {
        for (start, _) in code.match_indices(name) {
            let joined = start
                .checked_sub(1)
                .map(|index| bytes[index] as char)
                .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
            let rest = &code[start + name.len()..];
            let args = rest.trim_start();
            let Some(inside) = args.strip_prefix('(') else {
                continue;
            };
            let Some(after) = inside.trim_start().strip_prefix(')') else {
                continue;
            };
            if !joined {
                calls.push((name, start, code.len() - after.len()));
            }
        }
    }
    calls.sort_by_key(|(_, start, _)| *start);
    calls
}

/// Whether `expression` calls `failure()`, `always()` or `cancelled()`: the job then decides
/// for itself what its needs' results mean (and runs when they didn't pass). `success()` alone
/// doesn't: it only says what GitHub's implicit `success()` would.
pub fn decides_itself(expression: &str) -> bool {
    status_calls(expression)
        .iter()
        .any(|(name, _, _)| *name != "success")
}

/// Whether the status call at `start` is negated (`!cancelled()`): an odd number of `!` before
/// it, spaces between them allowed.
fn negated(expression: &str, start: usize) -> bool {
    let bangs = expression[..start]
        .chars()
        .rev()
        .filter(|c| !c.is_whitespace())
        .take_while(|c| *c == '!')
        .count();
    bangs % 2 == 1
}

/// Whether a job with this `if` can run when every job it needs passed: it calls `always()` or
/// `!cancelled()`, and neither `failure()`, a `cancelled()` that isn't negated, nor a negated
/// `success()` or `always()`. A job that
/// runs only when something failed or was cancelled never passes on a green run.
pub fn runs_when_needs_pass(expression: &str) -> bool {
    let mut runs = false;
    for (name, start, _) in status_calls(expression) {
        match name {
            "failure" => return false,
            "cancelled" if !negated(expression, start) => return false,
            // `!success()` and `!always()` are false when every need passed.
            "success" | "always" if negated(expression, start) => return false,
            "cancelled" | "always" => runs = true,
            _ => {}
        }
    }
    runs
}

/// Whether a job with this `if` runs only when something failed or was cancelled: the `if` is
/// nothing but `failure()` and `cancelled()` calls joined by `&&`, `||` and parentheses. On a
/// run where every other job passed it's always skipped.
pub fn runs_only_on_failure_or_cancel(expression: &str) -> bool {
    let calls = status_calls(expression);
    if calls.is_empty()
        || calls.iter().any(|(name, start, _)| {
            !matches!(*name, "failure" | "cancelled") || negated(expression, *start)
        })
    {
        return false;
    }
    let mut rest = String::new();
    let mut from = 0;
    for (_, start, end) in &calls {
        rest.push_str(&expression[from..*start]);
        from = *end;
    }
    rest.push_str(&expression[from..]);
    rest.chars()
        .all(|c| c.is_whitespace() || matches!(c, '(' | ')' | '&' | '|'))
}

/// `expression` with every `success()` call replaced by `replacement` (in parentheses), or
/// `None` when it has none.
pub fn replace_success(expression: &str, replacement: &str) -> Option<String> {
    let calls: Vec<_> = status_calls(expression)
        .into_iter()
        .filter(|(name, _, _)| *name == "success")
        .collect();
    if calls.is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut from = 0;
    for (_, start, end) in calls {
        out.push_str(&expression[from..start]);
        out.push('(');
        out.push_str(replacement);
        out.push(')');
        from = end;
    }
    out.push_str(&expression[from..]);
    Some(out)
}

/// The expression inside `${{ }}`, or the text itself when it isn't wrapped.
pub fn unwrap_expression(expression: &str) -> &str {
    crate::github_expr::whole_expression(expression).unwrap_or(expression.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_always_and_cancelled_decide_for_themselves_and_success_doesnt() {
        for expression in [
            "always()",
            "failure() && github.ref == 'refs/heads/main'",
            "!cancelled()",
            "github.event_name == 'push' || ALWAYS( )",
            "success() || failure()",
        ] {
            assert!(decides_itself(expression), "{expression}");
        }
        for expression in [
            "success()",
            "success () && github.event_name == 'push'",
            "github.ref == 'refs/heads/main'",
            "contains(github.event.head_commit.message, 'always()')",
            "steps.always.outputs.x == 'y'",
            "needs.my_failure.result == 'success'",
            "inputs.always",
            "format('{0}', always)",
        ] {
            assert!(!decides_itself(expression), "{expression}");
        }
    }

    #[test]
    fn tells_which_ifs_run_on_a_green_run() {
        for expression in [
            "always()",
            "!cancelled()",
            "! cancelled() && github.event_name == 'push'",
            "!!!cancelled()",
        ] {
            assert!(runs_when_needs_pass(expression), "{expression}");
        }
        for expression in [
            "cancelled()",
            "failure()",
            "always() && cancelled()",
            "!cancelled() && failure()",
            "!(cancelled())",
            "!!cancelled()",
            "!cancelled() && !success()",
            "!always()",
            "success()",
            "github.event_name == 'push'",
        ] {
            assert!(!runs_when_needs_pass(expression), "{expression}");
        }
    }

    #[test]
    fn tells_which_ifs_run_only_on_failure_or_cancel() {
        for expression in ["failure()", "cancelled()", "(failure() || cancelled())"] {
            assert!(runs_only_on_failure_or_cancel(expression), "{expression}");
        }
        for expression in [
            "failure() || github.event_name == 'schedule'",
            "!cancelled()",
            "always()",
            "success() || failure()",
            "!failure()",
            "github.ref == 'refs/heads/main'",
        ] {
            assert!(!runs_only_on_failure_or_cancel(expression), "{expression}");
        }
    }

    #[test]
    fn replaces_each_success_call() {
        assert_eq!(
            replace_success("success() && github.event_name == 'push'", "a && b").as_deref(),
            Some("(a && b) && github.event_name == 'push'")
        );
        assert_eq!(
            replace_success("SUCCESS ( ) || (success() && x)", "ok").as_deref(),
            Some("(ok) || ((ok) && x)")
        );
        assert_eq!(
            replace_success("contains(x, 'success()') && success()", "ok").as_deref(),
            Some("contains(x, 'success()') && (ok)")
        );
        assert_eq!(replace_success("github.ref == 'success()'", "ok"), None);
        assert_eq!(replace_success("x.success()", "ok"), None);
    }

    #[test]
    fn only_one_whole_expression_is_unwrapped() {
        assert_eq!(unwrap_expression(" ${{ a == 'b' }} "), "a == 'b'");
        assert_eq!(
            unwrap_expression("${{ format('}}', a) }}"),
            "format('}}', a)"
        );
        // Two expressions with text between aren't one: nothing to unwrap.
        assert_eq!(
            unwrap_expression("${{ a }} && ${{ b }}"),
            "${{ a }} && ${{ b }}"
        );
        assert_eq!(unwrap_expression("a && b"), "a && b");
    }
}
