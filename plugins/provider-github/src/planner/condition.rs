//! The job-level `if` the planner writes for the jobs it touches, and what it reads from a job's
//! own `if`.
use anyhow::{Result, bail};
use serde_yaml::Value;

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

/// The status functions a job's `if` can call, and where each call is: `(name, start, end)`,
/// byte offsets into `expression`, the call including its `()`. Text inside string literals
/// doesn't count, and names are case-insensitive, as in GitHub's expressions.
fn status_calls(expression: &str) -> Vec<(&'static str, usize, usize)> {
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
pub(super) fn decides_itself(expression: &str) -> bool {
    status_calls(expression)
        .iter()
        .any(|(name, _, _)| *name != "success")
}

/// `expression` with every `success()` call replaced by `replacement` (in parentheses), or
/// `None` when it has none.
pub(super) fn replace_success(expression: &str, replacement: &str) -> Option<String> {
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
}

#[cfg(test)]
mod planned_tests {
    use super::super::Planning;
    use cigen::plugin::protocol::JobDefinition;
    use serde_yaml::Mapping;

    fn job(id: &str, needs: &[&str], condition: Option<&str>) -> JobDefinition {
        let mut job = JobDefinition {
            id: id.into(),
            config_id: id.into(),
            skip_mode: "planner".into(),
            skip_flow: true,
            needs: needs.iter().map(|need| need.to_string()).collect(),
            ..JobDefinition::default()
        };
        if let Some(condition) = condition {
            job.extra.insert("if".into(), format!("'{condition}'"));
        }
        job
    }

    fn rendered_if(jobs: &[JobDefinition], id: &str) -> String {
        let planning = Planning::new(jobs, None, "cigen_gate".into())
            .unwrap()
            .unwrap();
        let job = jobs.iter().find(|job| job.id == id).unwrap();
        let mut map = Mapping::new();
        if let Some(condition) = job.extra.get("if") {
            map.insert("if".into(), crate::yaml::parse_yaml_value(condition));
        }
        planning.plan(job, &mut map).unwrap();
        map["if"].as_str().unwrap().to_string()
    }

    #[test]
    fn success_in_a_planned_jobs_if_becomes_the_planners_need_clauses() {
        let jobs = [
            job("build", &[], None),
            job(
                "integ",
                &["build"],
                Some("success() && github.event_name == ''push''"),
            ),
        ];
        assert_eq!(
            rendered_if(&jobs, "integ"),
            "${{ !cancelled() && needs.cigen_plan.outputs.plan_integ != 'skip' && \
             (((needs.build.result == 'success' || needs.cigen_plan.outputs.plan_build == 'skip')) \
             && github.event_name == 'push') }}"
        );
        assert_eq!(
            rendered_if(&jobs, "build"),
            "${{ !cancelled() && needs.cigen_plan.outputs.plan_build != 'skip' }}"
        );
    }
}
