//! A local action's inputs in its steps (#649): each `${{ inputs.X }}` takes the value the call
//! gives in `with:`, or else the input's `default:`, when that value is literal, so the files a
//! `run:` names through an input are hashed like any other (`cmd: sh tools/a.sh`). An input whose
//! value cigen can't know (an expression, or an input used inside a larger expression) makes the
//! job always run where it reaches a command: a step's `run:` or `shell:`, or an `env:` variable
//! its `run:` expands or whose value may name a file a program runs (`SCRIPT: tools/x.sh`, read by
//! a script or a nested action). Anywhere else (an `if:`, a nested action's `with:`, a token in
//! `env:`) it's left as written: a nested action that runs it refuses in turn.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// An expression that's one input: `inputs.name` or `inputs['name']`.
static BARE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?i)^\s*inputs\s*(?:\.\s*([A-Za-z_][A-Za-z0-9_-]*)|\[\s*['"]([^'"]+)['"]\s*\])\s*$"#,
    )
    .expect("a valid regex")
});

/// An expression that reads an input in any other way.
static READS_INPUTS: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\binputs\b").expect("a valid regex"));

/// What a `run:` refuses with.
pub(super) const WHY: &str = "gives a step's `run:` or `shell:`, or an `env:` variable its `run:` \
                              expands or that may name a file a program runs, an input whose value \
                              cigen can't know (an expression, or an input used inside a larger \
                              expression)";

/// Each input's value, by its name lowercased (GitHub's names are case-insensitive): the call's
/// `with:` value, else the default, else empty.
pub(in crate::inputs) fn values(
    metadata: &Value,
    with: Option<&Value>,
) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    if let Some(Value::Object(inputs)) = metadata.get("inputs") {
        for (name, input) in inputs {
            let default = input.get("default").map(scalar).unwrap_or_default();
            values.insert(name.to_lowercase(), default);
        }
    }
    if let Some(Value::Object(with)) = with {
        for (name, value) in with {
            values.insert(name.to_lowercase(), scalar(value));
        }
    }
    values
}

/// `steps` with each input a literal value replaces, or `Err` when one cigen can't know reaches
/// a command: a step's `run:` or `shell:`, or an `env:` variable its `run:` expands.
pub(in crate::inputs) fn substituted(
    steps: &Value,
    values: &BTreeMap<String, String>,
) -> Result<Value, &'static str> {
    walk(steps, values, false)
}

fn walk(
    value: &Value,
    values: &BTreeMap<String, String>,
    strict: bool,
) -> Result<Value, &'static str> {
    Ok(match value {
        Value::String(text) => {
            let (text, unknown) = text_substituted(text, values);
            // A backstop: an input left inside an expression, however it's spelled.
            if strict
                && (unknown
                    || expressions(&text)
                        .iter()
                        .any(|e| READS_INPUTS.is_match(e.2)))
            {
                return Err(WHY);
            }
            Value::String(text)
        }
        Value::Array(items) => Value::Array(
            (items.iter())
                .map(|item| walk(item, values, false))
                .collect::<Result<_, _>>()?,
        ),
        Value::Object(map) => {
            // What the shell runs, its inputs in.
            let run =
                (map.get("run").and_then(Value::as_str)).map(|run| text_substituted(run, values).0);
            let step = map.contains_key("run") || map.contains_key("uses");
            let mut out = Map::new();
            for (key, item) in map {
                let item = match (key.as_str(), item, run.as_deref()) {
                    ("run" | "shell", _, _) => walk(item, values, true)?,
                    ("env", Value::Object(env), _) if step => {
                        let mut vars = Map::new();
                        for (name, value) in env {
                            let strict = run.as_deref().is_some_and(|run| expands(run, name))
                                || !read_safely(name, value);
                            vars.insert(name.clone(), walk(value, values, strict)?);
                        }
                        Value::Object(vars)
                    }
                    _ => walk(item, values, false)?,
                };
                out.insert(key.clone(), item);
            }
            Value::Object(out)
        }
        other => other.clone(),
    })
}

/// Whether a program may read the variable `name`, as written in `value`, without running a file
/// it names: one a script the step runs, or a nested action, may read (`SCRIPT: tools/x.sh`), as
/// a job's own `env:` is judged (`Walk::env_vars`).
fn read_safely(name: &str, value: &Value) -> bool {
    let value = value.as_str().unwrap_or_default();
    crate::inputs::paths::wrapper_safe(name, value, &|text: &str| text.to_string())
}

/// Whether `run` reads the variable `name`: `$NAME`, `${NAME…}` or `${{ env.NAME }}`.
fn expands(run: &str, name: &str) -> bool {
    let name = regex::escape(name);
    Regex::new(&format!(
        r"\$\{{?{name}(?:[^A-Za-z0-9_]|$)|(?i:\benv\s*(?:\.\s*{name}\b|\[\s*'{name}'))"
    ))
    .is_ok_and(|read| read.is_match(run))
}

/// Each `${{ … }}` in `text`: its start, its end and what's inside. As the runner reads one, it
/// ends at the first `}}` outside a `'…'` string, across lines; one never closed runs to the end,
/// and says so.
fn expressions(text: &str) -> Vec<(usize, usize, &str, bool)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(open) = text[at..].find("${{").map(|offset| at + offset) {
        let inner = open + 3;
        let mut quoted = false;
        let mut end = None;
        let bytes = text.as_bytes();
        let mut index = inner;
        while index < bytes.len() {
            match bytes[index] {
                b'\'' => quoted = !quoted,
                b'}' if !quoted && bytes.get(index + 1) == Some(&b'}') => {
                    end = Some(index);
                    break;
                }
                _ => {}
            }
            index += 1;
        }
        let (close, after) = end.map_or((text.len(), text.len()), |end| (end, end + 2));
        found.push((open, after, &text[inner..close], end.is_some()));
        at = after;
    }
    found
}

/// `text` with each input a literal value replaces, and whether any other expression reads an
/// input.
fn text_substituted(text: &str, values: &BTreeMap<String, String>) -> (String, bool) {
    let mut unknown = false;
    let mut out = String::new();
    let mut at = 0;
    for (start, end, inner, closed) in expressions(text) {
        out.push_str(&text[at..start]);
        at = end;
        if !closed {
            unknown = true;
        } else if let Some(name) = BARE
            .captures(inner)
            .and_then(|bare| bare.get(1).or(bare.get(2)))
        {
            let value = values
                .get(&name.as_str().to_lowercase())
                .cloned()
                .unwrap_or_default();
            if !value.contains("${{") {
                out.push_str(&value);
                continue;
            }
            unknown = true;
        } else if READS_INPUTS.is_match(inner) {
            unknown = true;
        }
        out.push_str(&text[start..end]);
    }
    out.push_str(&text[at..]);
    (out, unknown)
}

/// A YAML scalar as GitHub passes it: a string as it is, a number or boolean as written.
fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests;
