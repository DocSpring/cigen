//! GitHub Actions expressions: `${{ ... }}` interpolation and `if:` conditions.

mod eval;
mod functions;
mod lexer;
mod parser;
mod value;

pub use eval::{Scope, Status};
pub use functions::from_json;
pub(crate) use functions::to_json;
pub use value::Value;

use anyhow::{Context, Result, bail};

/// Replaces every `${{ expr }}` in `text` with the expression's string value. Status functions
/// are refused, as GitHub refuses the whole workflow file for one outside an `if:`
/// ("Unrecognized function: 'cancelled'").
pub fn interpolate(text: &str, scope: &Scope) -> Result<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("${{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 3..];
        let end = closing_braces(after).with_context(|| format!("unclosed `${{{{` in `{text}`"))?;
        let source = &after[..end];
        let expr = parser::parse(source)?;
        if eval::uses_status_function(&expr) {
            bail!(
                "`${{{{{source}}}}}` calls a status function, which GitHub allows only in `if:`: it rejects the workflow file"
            );
        }
        let value = eval::evaluate(&expr, scope)
            .with_context(|| format!("evaluating `${{{{{source}}}}}`"))?;
        out.push_str(&value.to_interpolated_string());
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

/// The value of one expression (the text inside `${{ }}`), not turned into a string: what a
/// key such as `strategy.matrix` takes when it's a single `${{ }}`. Status functions are refused,
/// as in [`interpolate`].
pub(crate) fn value(source: &str, scope: &Scope) -> Result<Value> {
    let expr = parser::parse(source)?;
    if eval::uses_status_function(&expr) {
        bail!(
            "`${{{{{source}}}}}` calls a status function, which GitHub allows only in `if:`: it rejects the workflow file"
        );
    }
    eval::evaluate(&expr, scope)
}

/// Checks the `${{ }}` expressions in `text` (anything but an `if:`) as GitHub does before it
/// runs a workflow: none may call a status function. An expression mockci can't parse is left
/// for when it's evaluated.
pub fn check_interpolation(text: &str) -> Result<()> {
    let mut rest = text;
    while let Some(start) = rest.find("${{") {
        let after = &rest[start + 3..];
        let end = closing_braces(after).with_context(|| format!("unclosed `${{{{` in `{text}`"))?;
        let source = &after[..end];
        if parser::parse(source).is_ok_and(|expr| eval::uses_status_function(&expr)) {
            bail!(
                "`${{{{{source}}}}}` calls a status function, which GitHub allows only in `if:`: it rejects the workflow file"
            );
        }
        rest = &after[end + 2..];
    }
    Ok(())
}

/// Evaluates an `if:` condition. As on GitHub, the `${{ }}` wrapper is optional, and a
/// condition without a status function (`success()`, `failure()`, `always()`, `cancelled()`)
/// only passes when everything before it succeeded.
pub fn evaluate_condition(condition: Option<&str>, scope: &Scope) -> Result<bool> {
    let source = condition.map(str::trim).unwrap_or("");
    let source = strip_wrapper(source);
    if source.is_empty() {
        return Ok(scope.status == Status::Success);
    }
    let expr = parser::parse(source)?;
    if !eval::uses_status_function(&expr) && scope.status != Status::Success {
        return Ok(false);
    }
    let value =
        eval::evaluate(&expr, scope).with_context(|| format!("evaluating `if: {source}`"))?;
    Ok(value.is_truthy())
}

/// Strips `${{ }}` when it wraps the whole condition. A condition with text outside the
/// wrapper is a string, which is always truthy on GitHub, and almost always a mistake.
fn strip_wrapper(source: &str) -> &str {
    let Some(inner) = source.strip_prefix("${{") else {
        return source;
    };
    match closing_braces(inner) {
        Some(end) if inner[end + 2..].trim().is_empty() => inner[..end].trim(),
        _ => source,
    }
}

/// The byte offset of the `}}` that closes an expression, skipping string literals.
fn closing_braces(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' if in_string && bytes.get(i + 1) == Some(&b'\'') => i += 1,
            b'\'' => in_string = !in_string,
            b'}' if !in_string && bytes.get(i + 1) == Some(&b'}') => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Fails when a condition mixes text with `${{ }}`, which GitHub treats as an always-true
/// string.
pub fn check_condition(condition: &str) -> Result<()> {
    let trimmed = condition.trim();
    if trimmed.contains("${{") && strip_wrapper(trimmed) == trimmed {
        bail!(
            "`if: {trimmed}` has text outside `${{{{ }}}}`, so GitHub treats it as a non-empty \
             string that is always true"
        );
    }
    Ok(())
}

/// The contexts a job's own `if:` may read: GitHub's contexts table allows only these in
/// `jobs.<job_id>.if`. Anything else (`matrix`, `strategy`, `env`) fails the workflow on GitHub;
/// mockci would read it as null and decide the job's `if` on that.
const JOB_IF_CONTEXTS: &[&str] = &["github", "needs", "vars", "inputs"];

/// Fails when a job's `if:` reads a context GitHub doesn't offer there.
pub fn check_job_condition(condition: &str) -> Result<()> {
    check_condition(condition)?;
    let source = strip_wrapper(condition.trim());
    if source.is_empty() {
        return Ok(());
    }
    let expr = parser::parse(source)?;
    let mut contexts = std::collections::BTreeSet::new();
    eval::contexts(&expr, &mut contexts);
    if let Some(name) = contexts.iter().find(|name| {
        !JOB_IF_CONTEXTS
            .iter()
            .any(|allowed| name.eq_ignore_ascii_case(allowed))
    }) {
        bail!(
            "`if: {}` reads the `{name}` context, which a job's `if` can't: GitHub allows only \
             `github`, `needs`, `vars` and `inputs` there (a matrix entry's values aren't known \
             until the job's `if` has passed)",
            condition.trim()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(contexts: Value) -> Scope {
        Scope {
            contexts,
            status: Status::Success,
            cancelled: false,
            workspace: None,
        }
    }

    fn steps_with_hit(hit: &str) -> Value {
        Value::object([
            ("env", Value::object::<&str>([])),
            (
                "steps",
                Value::object([(
                    "job_skip_cache",
                    Value::object([(
                        "outputs",
                        Value::object([("cache-hit", Value::string(hit))]),
                    )]),
                )]),
            ),
            ("runner", Value::object([("os", Value::string("Linux"))])),
        ])
    }

    #[test]
    fn interpolates_expressions_in_text() {
        let scope = scope(steps_with_hit("true"));
        let text = "key-${{ runner.os }}-${{ steps.job_skip_cache.outputs.cache-hit }}";
        assert_eq!(interpolate(text, &scope).unwrap(), "key-Linux-true");
    }

    #[test]
    fn braces_inside_strings_do_not_close_an_expression() {
        let scope = scope(steps_with_hit("true"));
        assert_eq!(
            interpolate("${{ format('{{x}}') }}", &scope).unwrap(),
            "{x}"
        );
    }

    #[test]
    fn conditions_apply_an_implicit_success() {
        let mut failed = scope(steps_with_hit("false"));
        failed.status = Status::Failure;
        let condition = Some("steps.job_skip_cache.outputs.cache-hit != 'true'");
        assert!(!evaluate_condition(condition, &failed).unwrap());
        assert!(evaluate_condition(Some("always()"), &failed).unwrap());
        assert!(evaluate_condition(condition, &scope(steps_with_hit("false"))).unwrap());
    }

    #[test]
    fn a_wrapped_condition_is_unwrapped() {
        let scope = scope(steps_with_hit("true"));
        let condition = Some("${{ env.ACT != 'true' }}");
        assert!(evaluate_condition(condition, &scope).unwrap());
    }

    #[test]
    fn text_outside_the_wrapper_is_rejected() {
        assert!(check_condition("${{ true }} && false").is_err());
        assert!(check_condition("${{ env.ACT != 'true' }}").is_ok());
    }

    #[test]
    fn object_filters_collect_a_property_of_every_item() {
        let job = |result: &str| Value::object([("result", Value::string(result))]);
        let scope = scope(Value::object([(
            "needs",
            Value::object([
                ("build", job("success")),
                ("test", job("cancelled")),
                ("docs", Value::object::<&str>([])),
            ]),
        )]));
        let eval = |source: &str| interpolate(&format!("${{{{ {source} }}}}"), &scope).unwrap();
        assert_eq!(
            eval("toJSON(needs.*.result)"),
            "[\n  \"success\",\n  \"cancelled\"\n]"
        );
        assert_eq!(eval("contains(needs.*.result, 'cancelled')"), "true");
        assert_eq!(eval("contains(needs.*.result, 'failure')"), "false");
        assert_eq!(eval("contains(needs.build.*, 'success')"), "true");
        assert!(parser::parse("needs.*[0]").is_err());
    }

    #[test]
    fn status_functions_are_refused_outside_if() {
        let scope = scope(steps_with_hit("true"));
        let error = interpolate("run cancelled: ${{ cancelled() }}", &scope).unwrap_err();
        assert!(error.to_string().contains("only in `if:`"), "{error}");
        assert!(interpolate("${{ !success() }}", &scope).is_err());
    }
}
