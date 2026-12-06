//! Giving a cigen `matrix:` instance its values in text: a whole `${{ matrix.<key> }}` becomes
//! the value, and `matrix.<key>` inside an expression (in `${{ }}`, or anywhere in an `if:`
//! without one, which GitHub reads as an expression) becomes the value as a literal: a string
//! quoted, a boolean or number bare. The instance is generated as a job with no provider matrix,
//! so a `matrix` read left in it would read nothing: one cigen can't resolve is an error.
//! GitHub's context names are case-insensitive, so `MATRIX.OS` is a read too.

use anyhow::{Result, bail};
use std::collections::BTreeMap;

/// An instance's values: as text, and as expression literals.
pub struct Entry {
    texts: BTreeMap<String, String>,
    literals: BTreeMap<String, String>,
}

impl Entry {
    pub fn new(texts: BTreeMap<String, String>, literals: BTreeMap<String, String>) -> Self {
        Self { texts, literals }
    }

    /// Every value a string.
    #[cfg(test)]
    pub fn strings(texts: &BTreeMap<String, String>) -> Self {
        let literals = texts
            .iter()
            .map(|(key, value)| (key.clone(), format!("'{}'", value.replace('\'', "''"))))
            .collect();
        Self::new(texts.clone(), literals)
    }

    /// The entry's spelling of `key`, which GitHub matches case-insensitively.
    fn key(&self, key: &str) -> Option<&str> {
        self.texts
            .keys()
            .find(|candidate| candidate.eq_ignore_ascii_case(key))
            .map(String::as_str)
    }

    fn text(&self, key: &str) -> Option<&str> {
        self.key(key).map(|key| self.texts[key].as_str())
    }

    fn literal(&self, key: &str) -> Option<&str> {
        self.key(key).map(|key| self.literals[key].as_str())
    }

    fn keys(&self) -> String {
        self.texts
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The value `text` stands for when it is one whole `${{ matrix.<key> }}` and the entry's value
/// is a boolean or a number, with that YAML type: `None` for text, or anything around the
/// expression.
pub fn whole_typed_value(text: &str, entry: &Entry) -> Option<serde_yaml::Value> {
    let spans = expressions(text);
    let [(start, end)] = spans.as_slice() else {
        return None;
    };
    if !text[..*start].trim().is_empty() || !text[*end..].trim().is_empty() {
        return None;
    }
    let literal = entry.literal(matrix_key(&text[start + 3..end - 2])?)?;
    if literal.starts_with('\'') {
        return None;
    }
    // A boolean or an integer's literal is its YAML spelling.
    match serde_yaml::from_str(literal).ok()? {
        value @ (serde_yaml::Value::Bool(_) | serde_yaml::Value::Number(_)) => Some(value),
        _ => None,
    }
}

/// `text` with the instance's values in it. `condition` says it's an `if:`, whose whole text is
/// an expression when it has no `${{ }}`.
pub fn substitute_text(text: &str, entry: &Entry, condition: bool) -> Result<String> {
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
    // A condition that is one whole `${{ matrix.<key> }}` is an expression of its own, so the
    // value goes in as a literal.
    let whole = condition && expressions(text).len() == 1 && {
        let (start, end) = expressions(text)[0];
        text[..start].trim().is_empty() && text[end..].trim().is_empty()
    };
    if condition && !whole {
        // Spliced into a condition's other text, the value would become code: `linux` reads as a
        // name, a quote in it breaks the expression, and `true` compares as text.
        if let Some(key) = expression_bodies(text).into_iter().find_map(matrix_key) {
            bail!(
                "`{}` puts `${{{{ matrix.{key} }}}}` inside other text in a condition; write the whole condition without `${{{{ }}}}` (`matrix.{key} == …`), or put every part inside one",
                text.trim()
            );
        }
    }
    let mut result = String::with_capacity(text.len());
    let mut last = 0;
    for (start, end) in expressions(text) {
        let expression = &text[start + 3..end - 2];
        result.push_str(&text[last..start]);
        match matrix_key(expression) {
            Some(key) if !whole => match entry.text(key) {
                Some(value) => result.push_str(value),
                None => bail!(
                    "`${{{{ matrix.{key} }}}}` names no key of the job's `matrix:`; its keys are {}",
                    entry.keys()
                ),
            },
            _ if reads_matrix(expression) => {
                result.push_str("${{");
                result.push_str(&substitute_expression(expression, entry)?);
                result.push_str("}}");
            }
            _ => result.push_str(&text[start..end]),
        }
        last = end;
    }
    result.push_str(&text[last..]);
    Ok(result)
}

/// The `${{ … }}` spans in `text`, as byte ranges including the braces. A `}}` inside a string
/// literal doesn't end one.
fn expressions(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut from = 0;
    while let Some(offset) = text[from..].find("${{") {
        let start = from + offset;
        let mut in_literal = false;
        let mut end = None;
        let body = &text[start + 3..];
        for (index, c) in body.char_indices() {
            if c == '\'' {
                in_literal = !in_literal;
            } else if !in_literal && body[index..].starts_with("}}") {
                end = Some(start + 3 + index + 2);
                break;
            }
        }
        let Some(end) = end else {
            break;
        };
        spans.push((start, end));
        from = end;
    }
    spans
}

/// `text` without its `${{ … }}` parts.
pub fn outside_expressions(text: &str) -> String {
    let mut outside = String::new();
    let mut last = 0;
    for (start, end) in expressions(text) {
        outside.push_str(&text[last..start]);
        outside.push(' ');
        last = end;
    }
    if let Some(open) = text[last..].find("${{") {
        // An unclosed `${{`: what follows isn't outside an expression either.
        outside.push_str(&text[last..last + open]);
    } else {
        outside.push_str(&text[last..]);
    }
    outside
}

/// The `${{ … }}` expressions in `text`, without their braces.
pub fn expression_bodies(text: &str) -> Vec<&str> {
    expressions(text)
        .into_iter()
        .map(|(start, end)| &text[start + 3..end - 2])
        .collect()
}

/// An expression with each `matrix.<key>` outside a string literal replaced by its literal.
fn substitute_expression(expression: &str, entry: &Entry) -> Result<String> {
    let mut result = String::with_capacity(expression.len());
    let mut in_literal = false;
    let mut index = 0;
    while index < expression.len() {
        let rest = &expression[index..];
        let c = rest.chars().next().expect("index is on a char boundary");
        if c == '\'' {
            in_literal = !in_literal;
        } else if !in_literal && starts_with_matrix(rest) && at_word_start(expression, index) {
            let after = &rest["matrix".len()..];
            let key: String = after
                .strip_prefix('.')
                .unwrap_or("")
                .chars()
                .take_while(|&c| is_key_char(c))
                .collect();
            if !after.chars().next().is_some_and(is_key_char) {
                if key.is_empty() {
                    bail!(
                        "`{}` reads the matrix other than as `matrix.<key>`, which is how cigen gives each instance its values; name each key, such as `matrix.{}`",
                        expression.trim(),
                        entry.texts.keys().next().map_or("os", String::as_str)
                    );
                }
                let Some(literal) = entry.literal(&key) else {
                    bail!(
                        "`matrix.{key}` in `{}` names no key of the job's `matrix:`; its keys are {}",
                        expression.trim(),
                        entry.keys()
                    );
                };
                result.push_str(literal);
                index += "matrix.".len() + key.len();
                continue;
            }
        }
        result.push(c);
        index += c.len_utf8();
    }
    Ok(result)
}

fn starts_with_matrix(text: &str) -> bool {
    text.get(.."matrix".len())
        .is_some_and(|word| word.eq_ignore_ascii_case("matrix"))
}

fn is_key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Whether `matrix` at `index` starts a name rather than ending one (`steps.matrix`, `my_matrix`).
fn at_word_start(text: &str, index: usize) -> bool {
    // `-` is a name character in GitHub's expressions (`needs.setup-matrix`, `inputs.run-matrix`).
    !text[..index].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// The key of an expression that is exactly `matrix.<key>`.
pub fn matrix_key(expression: &str) -> Option<&str> {
    let trimmed = expression.trim();
    if !starts_with_matrix(trimmed) {
        return None;
    }
    let key = trimmed["matrix".len()..].strip_prefix('.')?;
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
    let lower = code.to_ascii_lowercase();
    lower
        .match_indices("matrix")
        .any(|(index, _)| at_word_start(&lower, index))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> Entry {
        let texts = [
            ("os", "linux"),
            ("target", "it's"),
            ("experimental", "false"),
        ]
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
        let mut entry = Entry::strings(&texts);
        entry
            .literals
            .insert("experimental".to_string(), "false".to_string());
        entry
    }

    fn sub(text: &str, condition: bool) -> String {
        substitute_text(text, &entry(), condition).unwrap()
    }

    #[test]
    fn a_bare_condition_is_an_expression() {
        assert_eq!(
            sub("matrix.os == 'linux' && success()", true),
            "'linux' == 'linux' && success()"
        );
        // Outside an `if:`, bare text is only text.
        assert_eq!(sub("matrix.os", false), "matrix.os");
    }

    #[test]
    fn inside_an_expression_a_value_is_a_literal() {
        assert_eq!(
            sub("${{ matrix.target != '' }}", false),
            "${{ 'it''s' != '' }}"
        );
        assert_eq!(sub("echo ${{ matrix.os }}", false), "echo linux");
        // A boolean stays a boolean, so negating it works.
        assert_eq!(sub("!matrix.experimental", true), "!false");
    }

    #[test]
    fn a_condition_of_one_whole_reference_gets_a_literal() {
        assert_eq!(sub("${{ matrix.os }}", true), "${{ 'linux' }}");
    }

    #[test]
    fn a_whole_reference_inside_a_conditions_text_is_refused() {
        // Spliced in, the value would become code: `linux == 'linux'` names a context, a quote
        // in the value breaks the expression, and `${{ matrix.e }} == true` compares text.
        for text in [
            "${{ matrix.os }} == 'linux'",
            "'${{ matrix.os }}' == 'linux'",
            "${{ matrix.experimental }} == true && ${{ success() }}",
        ] {
            let error = substitute_text(text, &entry(), true)
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("puts `${{ matrix.") && error.contains("without `${{ }}`"),
                "{text}: {error}"
            );
        }
        // Outside a condition it's text, and the value goes in as written.
        assert_eq!(
            sub("${{ matrix.os }} == 'linux'", false),
            "linux == 'linux'"
        );
    }

    #[test]
    fn a_name_with_a_dash_before_matrix_isnt_a_read() {
        for text in [
            "inputs.run-matrix == 'true'",
            "needs.setup-matrix.outputs.x == 'y'",
            "needs.setup-matrix.result == 'success' && matrix.os == 'linux'",
        ] {
            let expected = text.replace("&& matrix.os", "&& 'linux'");
            assert_eq!(sub(text, true), expected, "{text}");
        }
        assert!(!reads_matrix(" needs.setup-matrix.outputs.x "));
    }

    #[test]
    fn matrix_is_matched_case_insensitively() {
        assert_eq!(sub("MATRIX.OS == 'linux'", true), "'linux' == 'linux'");
        assert_eq!(sub("echo ${{ Matrix.os }}", false), "echo linux");
    }

    #[test]
    fn a_closing_brace_in_a_literal_doesnt_end_an_expression() {
        assert_eq!(
            sub("${{ format('}}{0}', matrix.os) }}", false),
            "${{ format('}}{0}', 'linux') }}"
        );
    }

    #[test]
    fn literals_and_other_names_are_left_alone() {
        let text = "format('matrix.os {0}', steps.matrix.outputs.x) == my_matrix.os";
        assert_eq!(sub(text, true), text);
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
        assert!(reads_matrix(" toJSON(MATRIX) "));
        assert!(!reads_matrix(" steps.matrix.outputs.x "));
    }
}
