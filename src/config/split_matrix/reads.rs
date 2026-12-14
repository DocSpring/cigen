//! Which jobs read a matrix job's `needs` context, from the expressions GitHub evaluates.

use crate::schema::CigenConfig;
use serde_yaml::Value;

/// A job that needs `id` and reads its `needs` context, which a job per entry can't give as the
/// matrix did: by name, or every need at once (`needs[…]`, `toJSON(needs)`).
pub(super) fn needs_reader(config: &CigenConfig, id: &str) -> Option<String> {
    config
        .jobs
        .iter()
        .filter(|(_, job)| job.needs.iter().any(|need| need == id))
        .find(|(_, job)| {
            let value = serde_yaml::to_value(job).unwrap_or(Value::Null);
            expressions(&value, false)
                .iter()
                .any(|expression| reads_need(&expression.to_ascii_lowercase(), id))
        })
        .map(|(reader, _)| reader.clone())
}

/// Every expression in `value`: each `${{ … }}`, and the whole of an `if:`, which GitHub reads
/// as an expression without one.
pub(super) fn expressions(value: &Value, is_if: bool) -> Vec<String> {
    match value {
        Value::String(text) if is_if => vec![text.clone()],
        Value::String(text) => {
            let mut found = Vec::new();
            let mut rest = text.as_str();
            while let Some(at) = rest.find("${{") {
                let inner = &rest[at + 3..];
                let end = closing(inner);
                found.push(inner[..end].to_string());
                rest = &inner[end..];
            }
            found
        }
        Value::Sequence(items) => items
            .iter()
            .flat_map(|item| expressions(item, false))
            .collect(),
        Value::Mapping(map) => map
            .iter()
            .flat_map(|(key, item)| expressions(item, key.as_str() == Some("if")))
            .collect(),
        Value::Tagged(tagged) => expressions(&tagged.value, is_if),
        _ => Vec::new(),
    }
}

/// Where the expression that starts `inner` ends: the first `}}` outside a string literal
/// (`format('{0}}}', needs.test.result)`). GitHub's literals are single-quoted, with `''` for a
/// quote, so each `'` flips in or out of one. With no close, the rest of the text.
fn closing(inner: &str) -> usize {
    let mut quoted = false;
    for (at, c) in inner.char_indices() {
        match c {
            '\'' => quoted = !quoted,
            '}' if !quoted && inner[at..].starts_with("}}") => return at,
            _ => {}
        }
    }
    inner.len()
}

/// Whether `expression` (lowercased) reads the `needs` context of `id`. Any `needs` there is a
/// read (`toJSON( needs )`, `needs[…]`, `needs.*`, `needs` passed as a value) except
/// `needs.<another id>`, whitespace allowed around the dot (`needs . test-mypy` isn't `test`).
pub(super) fn reads_need(expression: &str, id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    expression.match_indices("needs").any(|(at, word)| {
        let before = expression[..at].chars().next_back();
        let after = &expression[at + word.len()..];
        if before.is_some_and(|c| ident(c) || c == '.') || after.starts_with(ident) {
            return false;
        }
        let Some(after_dot) = after.trim_start().strip_prefix('.') else {
            return true;
        };
        let name: String = after_dot
            .trim_start()
            .chars()
            .take_while(|c| ident(*c))
            .collect();
        name.is_empty() || name == id
    })
}
