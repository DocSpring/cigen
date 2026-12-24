//! What a job whose `runs-on` is an expression passes `cigen hash --runs-on`: a GitHub
//! expression that evaluates its `runs-on` the same way in the planner's hashes step and in the
//! job's own hash step (`crate::hashing::runs_on`). It can only read what's the same in both
//! jobs: `vars`, `inputs` and `github`, except `github.job` and `github.action*`, which name the
//! job or step evaluating it. One that reads anything else (`needs`, `matrix`, `strategy`) can't
//! be evaluated in the planner, so the job isn't planned.

use crate::github_expr::{expressions, whole_expression};
use serde_yaml::Value;

/// The contexts a `runs-on` may read for its value to be evaluated in another job.
const SHARED: [&str; 3] = ["github", "vars", "inputs"];

/// The contexts GitHub lets a `runs-on` read, which a step of the same job can read too.
const IN_JOB: [&str; 6] = ["github", "needs", "strategy", "matrix", "vars", "inputs"];

/// [`runs_on_value`] for the job's own hash step, where `needs`, `strategy` and `matrix` are
/// what the runner saw as well (STATUS known problem 46). `Err` when an expression reads
/// anything else, which GitHub doesn't give a `runs-on`, so the step can't evaluate it as the
/// runner was picked.
pub fn runs_on_value_in_job(runs_on: Option<&Value>, image: &str) -> Result<String, String> {
    value_reading(runs_on, image, |expression| {
        reads(expression).into_iter().find(|name| {
            let context = name.split('.').next().unwrap_or(name);
            !IN_JOB.contains(&context)
        })
    })
}

/// The expression for the job's resolved runner, given its `runs-on` (or, without one, its
/// `image`, which becomes the runner): `${{ toJSON(<expr>) }}` when the runner is one
/// expression, else the runner as JSON, whose expressions GitHub fills in where they stand.
/// `Err` with the reason when an expression reads what the planner can't see.
pub fn runs_on_value(runs_on: Option<&Value>, image: &str) -> Result<String, String> {
    value_reading(runs_on, image, unshared).map_err(|context| {
        format!(
            "its runner reads `{context}`, which the planner can't evaluate, so it checks its own pass"
        )
    })
}

/// The runner's value expression, or `Err` with the first thing `refused` finds an expression
/// reading.
fn value_reading(
    runs_on: Option<&Value>,
    image: &str,
    refused: impl Fn(&str) -> Option<String>,
) -> Result<String, String> {
    let runner = runs_on
        .cloned()
        .unwrap_or_else(|| Value::String(image.to_string()));
    let mut texts = Vec::new();
    strings(&runner, &mut texts);
    for text in &texts {
        for expression in expressions(text) {
            if let Some(context) = refused(expression) {
                return Err(context);
            }
        }
    }
    if let Value::String(text) = &runner
        && let Some(inner) = whole_expression(text)
    {
        return Ok(format!("${{{{ toJSON({inner}) }}}}"));
    }
    serde_json::to_string(&runner).map_err(|error| error.to_string())
}

/// Every string in a YAML value, keys included.
fn strings<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => out.push(text),
        Value::Sequence(items) => items.iter().for_each(|item| strings(item, out)),
        Value::Mapping(map) => map.iter().for_each(|(key, item)| {
            strings(key, out);
            strings(item, out);
        }),
        Value::Tagged(tagged) => strings(&tagged.value, out),
        _ => {}
    }
}

/// The first thing `expression` reads that isn't the same in every job of the run, if any.
fn unshared(expression: &str) -> Option<String> {
    reads(expression).into_iter().find(|name| {
        let context = name.split('.').next().unwrap_or(name);
        !SHARED.contains(&context)
            || name == "github"
            || name == "github.job"
            || name.starts_with("github.action")
    })
}

/// The contexts `expression` reads, by name in lower case, function names and literals left out.
/// `github` is given with its property (`github.ref`), or bare when it's read whole or indexed.
fn reads(expression: &str) -> Vec<String> {
    let code = without_strings(expression);
    let chars: Vec<char> = code.chars().collect();
    let mut names = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let follows_word = i > 0 && {
            let before = chars[i - 1];
            before == '.' || before.is_ascii_alphanumeric() || before == '_' || before == '-'
        };
        if (c.is_ascii_alphabetic() || c == '_') && !follows_word {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '-')
            {
                i += 1;
            }
            // Context and property names are case-insensitive in GitHub's expressions, as in
            // mockci's: `VARS.RUNNER` reads `vars`.
            let name: String = chars[start..i]
                .iter()
                .collect::<String>()
                .to_ascii_lowercase();
            let mut next = i;
            while next < chars.len() && chars[next].is_whitespace() {
                next += 1;
            }
            let call = chars.get(next) == Some(&'(');
            let literal = matches!(name.as_str(), "true" | "false" | "null");
            if call || literal {
                continue;
            }
            if name == "github" && chars.get(next) == Some(&'.') {
                let property: String = chars[next + 1..]
                    .iter()
                    .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
                    .collect::<String>()
                    .to_ascii_lowercase();
                names.push(format!("github.{property}"));
            } else {
                names.push(name);
            }
            continue;
        }
        i += 1;
    }
    names
}

/// Whether the job's runner, as given to [`runs_on_value`], reads the `vars` context. A job with
/// a GitHub `environment` sees that environment's variables too, which the planner doesn't.
pub fn runner_reads_vars(runs_on: Option<&Value>, image: &str) -> bool {
    let runner = runs_on
        .cloned()
        .unwrap_or_else(|| Value::String(image.to_string()));
    let mut texts = Vec::new();
    strings(&runner, &mut texts);
    texts
        .iter()
        .flat_map(|text| expressions(text))
        .any(|expression| reads(expression).iter().any(|name| name == "vars"))
}

/// `expression` with its string literals (`'…'`, with `''` for a quote) emptied, so their text
/// isn't read as names.
fn without_strings(expression: &str) -> String {
    let mut out = String::new();
    let mut in_string = false;
    let mut chars = expression.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' {
            if in_string && chars.peek() == Some(&'\'') {
                chars.next();
                continue;
            }
            in_string = !in_string;
            out.push('\'');
        } else if !in_string {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::runs_on_value;
    use serde_yaml::Value;

    fn value(runs_on: &str) -> Result<String, String> {
        let runs_on: Value = serde_yaml::from_str(runs_on).unwrap();
        runs_on_value(Some(&runs_on), "")
    }

    #[test]
    fn one_expression_is_evaluated_as_json() {
        assert_eq!(
            value(r#"${{ fromJSON(vars.RUNNER || '"ubuntu-latest"') }}"#).unwrap(),
            r#"${{ toJSON(fromJSON(vars.RUNNER || '"ubuntu-latest"')) }}"#
        );
        assert_eq!(
            value("${{ inputs.runner }}").unwrap(),
            "${{ toJSON(inputs.runner) }}"
        );
        assert_eq!(
            runs_on_value(None, "${{ vars.IMAGE }}").unwrap(),
            "${{ toJSON(vars.IMAGE) }}"
        );
    }

    #[test]
    fn context_names_are_read_in_any_case() {
        assert_eq!(
            value("${{ VARS.RUNNER || 'ubuntu-latest' }}").unwrap(),
            "${{ toJSON(VARS.RUNNER || 'ubuntu-latest') }}"
        );
        assert!(value("${{ GITHUB.ref == 'x' && 'a' || 'b' }}").is_ok());
        assert!(value("${{ Inputs.runner }}").is_ok());
        for unshared in [
            "${{ MATRIX.os }}",
            "${{ GITHUB.JOB }}",
            "${{ Needs.a.outputs.r }}",
        ] {
            assert!(value(unshared).is_err(), "{unshared}");
        }
        let runs_on = Value::from("${{ VARS.RUNNER }}");
        assert!(super::runner_reads_vars(Some(&runs_on), ""));
    }

    #[test]
    fn braces_in_a_literal_dont_end_the_expression() {
        let runner = "${{ format('{0}{1}', '}}' == 'x' && 'x' || '', matrix.os) }}";
        assert!(
            value(runner).is_err(),
            "the matrix read after the literal is seen"
        );
        let runner = "${{ format('{0}', '}}') || vars.RUNNER }}";
        assert_eq!(
            value(runner).unwrap(),
            "${{ toJSON(format('{0}', '}}') || vars.RUNNER) }}"
        );
        let runs_on = Value::from(runner);
        assert!(super::runner_reads_vars(Some(&runs_on), ""));
    }

    #[test]
    fn other_runners_are_json_with_their_expressions_in_place() {
        assert_eq!(
            value("ubuntu-${{ vars.VERSION }}").unwrap(),
            r#""ubuntu-${{ vars.VERSION }}""#
        );
        assert_eq!(
            value("[self-hosted, '${{ vars.POOL }}']").unwrap(),
            r#"["self-hosted","${{ vars.POOL }}"]"#
        );
        assert_eq!(
            value("{ group: '${{ github.repository_owner }}-runners' }").unwrap(),
            r#"{"group":"${{ github.repository_owner }}-runners"}"#
        );
    }

    #[test]
    fn what_differs_between_jobs_is_refused() {
        for (runs_on, reads) in [
            ("${{ matrix.os }}", "matrix"),
            ("${{ needs.setup.outputs.runner }}", "needs"),
            ("${{ strategy.job-index == 0 && 'a' || 'b' }}", "strategy"),
            ("${{ github.job == 'x' && 'a' || 'b' }}", "github.job"),
            ("${{ github.action_path }}", "github.action_path"),
            ("${{ github['job'] }}", "github"),
            ("${{ env.RUNNER }}", "env"),
            ("[self-hosted, '${{ matrix.pool }}']", "matrix"),
        ] {
            let reason = value(runs_on).unwrap_err();
            assert!(
                reason.contains(&format!("`{reads}`")),
                "{runs_on}: {reason}"
            );
        }
        // Names inside strings, and functions and literals, aren't contexts.
        assert!(value("${{ vars.A == 'matrix.os' && 'x' || format('{0}', true) }}").is_ok());
        assert!(value("${{ github.repository == 'it''s' && 'a' || 'b' }}").is_ok());
    }
}
