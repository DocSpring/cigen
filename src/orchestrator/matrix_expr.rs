//! Giving a cigen `matrix:` instance its values in text: a whole `${{ matrix.<key> }}` becomes
//! the value, and `matrix.<key>` inside an expression (in `${{ }}`, or anywhere in an `if:`
//! without one, which GitHub reads as an expression) becomes the value as a string literal. The
//! instance is generated as a job with no provider matrix, so a `matrix` read left in it would
//! read nothing: one cigen can't resolve is an error.

use anyhow::{Result, bail};
use std::collections::BTreeMap;

/// `text` with the instance's values in it. `condition` says it's an `if:`, whose whole text is
/// an expression when it has no `${{ }}`.
pub fn substitute_text(
    text: &str,
    entry: &BTreeMap<String, String>,
    condition: bool,
) -> Result<String> {
    if condition && !text.contains("${{") {
        return substitute_expression(text, entry);
    }
    if condition && reads_matrix(&outside_expressions(text)) {
        // GitHub reads a condition with `${{ }}` in it as text around those expressions, so a
        // bare `matrix` beside one would reach the job as written.
        bail!(
            "`{}` reads the matrix outside `${{{{ }}}}` in a condition that also has one; write the whole condition without `${{{{ }}}}`, or put every part inside it",
            text.trim()
        );
    }
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${{") {
        let Some(length) = rest[start..].find("}}") else {
            break;
        };
        let expression = &rest[start + 3..start + length];
        result.push_str(&rest[..start]);
        match matrix_key(expression) {
            Some(key) => match entry.get(key) {
                Some(value) => result.push_str(value),
                None => bail!(
                    "`${{{{ matrix.{key} }}}}` names no key of the job's `matrix:`; its keys are {}",
                    keys(entry)
                ),
            },
            None if reads_matrix(expression) => {
                result.push_str("${{");
                result.push_str(&substitute_expression(expression, entry)?);
                result.push_str("}}");
            }
            None => result.push_str(&rest[start..start + length + 2]),
        }
        rest = &rest[start + length + 2..];
    }
    result.push_str(rest);
    Ok(result)
}

/// An expression with each `matrix.<key>` outside a string literal replaced by the value as a
/// literal (`'aarch64'`, with `''` for a quote).
fn substitute_expression(expression: &str, entry: &BTreeMap<String, String>) -> Result<String> {
    let mut result = String::with_capacity(expression.len());
    let mut in_literal = false;
    let mut index = 0;
    while index < expression.len() {
        let rest = &expression[index..];
        let c = rest.chars().next().expect("index is on a char boundary");
        if c == '\'' {
            in_literal = !in_literal;
        } else if !in_literal && rest.starts_with("matrix") && at_word_start(expression, index) {
            let after = &rest["matrix".len()..];
            let key: String = after
                .strip_prefix('.')
                .unwrap_or("")
                .chars()
                .take_while(|&c| is_key_char(c))
                .collect();
            let continues = after.chars().next().is_some_and(is_key_char);
            if !continues {
                if key.is_empty() {
                    bail!(
                        "`{}` reads the matrix other than as `matrix.<key>`, which is how cigen gives each instance its values; name each key, such as `matrix.{}`",
                        expression.trim(),
                        entry.keys().next().map_or("os", String::as_str)
                    );
                }
                let Some(value) = entry.get(&key) else {
                    bail!(
                        "`matrix.{key}` in `{}` names no key of the job's `matrix:`; its keys are {}",
                        expression.trim(),
                        keys(entry)
                    );
                };
                result.push('\'');
                result.push_str(&value.replace('\'', "''"));
                result.push('\'');
                index += "matrix.".len() + key.len();
                continue;
            }
        }
        result.push(c);
        index += c.len_utf8();
    }
    Ok(result)
}

/// `text` without its `${{ … }}` parts.
pub fn outside_expressions(text: &str) -> String {
    let mut outside = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("${{") {
        outside.push_str(&rest[..start]);
        outside.push(' ');
        match rest[start..].find("}}") {
            Some(length) => rest = &rest[start + length + 2..],
            None => return outside,
        }
    }
    outside.push_str(rest);
    outside
}

fn keys(entry: &BTreeMap<String, String>) -> String {
    entry
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

fn is_key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Whether `matrix` at `index` starts a name rather than ending one (`steps.matrix`, `my_matrix`).
fn at_word_start(text: &str, index: usize) -> bool {
    !text[..index].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.')
}

/// The key of an expression that is exactly `matrix.<key>`.
pub fn matrix_key(expression: &str) -> Option<&str> {
    let key = expression.trim().strip_prefix("matrix.")?;
    let plain = !key.is_empty() && key.chars().all(is_key_char);
    plain.then_some(key)
}

/// Whether an expression reads `matrix` outside a string literal.
pub fn reads_matrix(expression: &str) -> bool {
    // A string literal (`'...'`, with `''` for a quote) is text, never a read.
    let code: String = expression
        .split('\'')
        .step_by(2)
        .collect::<Vec<_>>()
        .join(" ");
    code.match_indices("matrix")
        .any(|(index, _)| at_word_start(&code, index))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> BTreeMap<String, String> {
        [("os", "linux"), ("target", "it's")]
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn a_bare_condition_is_an_expression() {
        assert_eq!(
            substitute_text("matrix.os == 'linux' && success()", &entry(), true).unwrap(),
            "'linux' == 'linux' && success()"
        );
        // Outside an `if:`, bare text is only text.
        assert_eq!(
            substitute_text("matrix.os", &entry(), false).unwrap(),
            "matrix.os"
        );
    }

    #[test]
    fn inside_an_expression_a_value_is_a_quoted_literal() {
        assert_eq!(
            substitute_text("${{ matrix.target != '' }}", &entry(), false).unwrap(),
            "${{ 'it''s' != '' }}"
        );
        assert_eq!(
            substitute_text("echo ${{ matrix.os }}", &entry(), false).unwrap(),
            "echo linux"
        );
    }

    #[test]
    fn literals_and_other_names_are_left_alone() {
        let text = "format('matrix.os {0}', steps.matrix.outputs.x) == my_matrix.os";
        assert_eq!(substitute_text(text, &entry(), true).unwrap(), text);
    }

    #[test]
    fn reads_cigen_cant_resolve_are_errors() {
        for (text, expected) in [
            (
                "toJSON(matrix) != ''",
                "reads the matrix other than as `matrix.<key>`",
            ),
            (
                "matrix['os'] == 'linux'",
                "reads the matrix other than as `matrix.<key>`",
            ),
            (
                "matrix.arch == 'x64'",
                "`matrix.arch` in `matrix.arch == 'x64'` names no key",
            ),
            (
                "matrix.os == 'linux' && ${{ success() }}",
                "reads the matrix outside `${{ }}`",
            ),
        ] {
            let error = substitute_text(text, &entry(), true)
                .unwrap_err()
                .to_string();
            assert!(error.contains(expected), "{text}: {error}");
        }
    }

    #[test]
    fn the_word_matrix_in_a_string_literal_isnt_a_read() {
        assert!(!reads_matrix(" format('matrix {0}', github.sha) "));
        assert!(!reads_matrix(" format('it''s matrix', github.sha) "));
        assert!(reads_matrix(" format('{0}', matrix.os) "));
        assert!(reads_matrix(" toJSON(matrix) "));
        assert!(!reads_matrix(" steps.matrix.outputs.x "));
    }
}
