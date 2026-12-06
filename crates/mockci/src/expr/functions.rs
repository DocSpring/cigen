//! Built-in expression functions.

use super::eval::{Scope, Status};
use super::value::{Value, loose_equals};
use anyhow::{Context, Result, bail};
use globset::{Glob, GlobSetBuilder};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use walkdir::WalkDir;

pub fn call(name: &str, args: &[Value], scope: &Scope) -> Result<Value> {
    Ok(match name {
        "success" => Value::Bool(scope.status == Status::Success),
        "failure" => Value::Bool(scope.status == Status::Failure),
        "always" => Value::Bool(true),
        "cancelled" => Value::Bool(scope.cancelled),
        "contains" => {
            let [search, item] = two(name, args)?;
            Value::Bool(match search {
                Value::Array(items) => items.iter().any(|candidate| loose_equals(candidate, item)),
                other => other
                    .to_interpolated_string()
                    .to_ascii_lowercase()
                    .contains(&item.to_interpolated_string().to_ascii_lowercase()),
            })
        }
        "startswith" => {
            let [text, prefix] = two(name, args)?;
            Value::Bool(
                text.to_interpolated_string()
                    .to_ascii_lowercase()
                    .starts_with(&prefix.to_interpolated_string().to_ascii_lowercase()),
            )
        }
        "endswith" => {
            let [text, suffix] = two(name, args)?;
            Value::Bool(
                text.to_interpolated_string()
                    .to_ascii_lowercase()
                    .ends_with(&suffix.to_interpolated_string().to_ascii_lowercase()),
            )
        }
        "format" => format(args)?,
        "join" => {
            let separator = args
                .get(1)
                .map_or_else(|| ",".to_string(), Value::to_interpolated_string);
            match args.first() {
                Some(Value::Array(items)) => Value::String(
                    items
                        .iter()
                        .map(Value::to_interpolated_string)
                        .collect::<Vec<_>>()
                        .join(&separator),
                ),
                Some(other) => Value::String(other.to_interpolated_string()),
                None => bail!("join() needs at least one argument"),
            }
        }
        "tojson" => {
            let [value] = one(name, args)?;
            Value::String(serde_json::to_string_pretty(&to_json(value))?)
        }
        "fromjson" => {
            let [value] = one(name, args)?;
            let text = value.to_interpolated_string();
            let parsed: serde_json::Value = serde_json::from_str(&text)
                .with_context(|| format!("fromJSON() got invalid JSON: {text}"))?;
            from_json(&parsed)
        }
        "hashfiles" => hash_files(args, scope)?,
        other => bail!("unknown function `{other}()`"),
    })
}

fn one<'a>(name: &str, args: &'a [Value]) -> Result<[&'a Value; 1]> {
    match args {
        [a] => Ok([a]),
        _ => bail!("{name}() takes 1 argument, got {}", args.len()),
    }
}

fn two<'a>(name: &str, args: &'a [Value]) -> Result<[&'a Value; 2]> {
    match args {
        [a, b] => Ok([a, b]),
        _ => bail!("{name}() takes 2 arguments, got {}", args.len()),
    }
}

fn format(args: &[Value]) -> Result<Value> {
    let Some((template, rest)) = args.split_first() else {
        bail!("format() needs a format string");
    };
    let template = template.to_interpolated_string();
    let chars: Vec<char> = template.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' if chars.get(i + 1) == Some(&'{') => {
                out.push('{');
                i += 2;
            }
            '}' if chars.get(i + 1) == Some(&'}') => {
                out.push('}');
                i += 2;
            }
            '{' => {
                let end = chars[i..]
                    .iter()
                    .position(|c| *c == '}')
                    .map(|offset| i + offset)
                    .with_context(|| format!("unclosed `{{` in format string `{template}`"))?;
                let index: usize = chars[i + 1..end]
                    .iter()
                    .collect::<String>()
                    .parse()
                    .with_context(|| format!("invalid placeholder in `{template}`"))?;
                let value = rest.get(index).with_context(|| {
                    format!("format string `{template}` has no argument {index}")
                })?;
                out.push_str(&value.to_interpolated_string());
                i = end + 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    Ok(Value::String(out))
}

/// `hashFiles`: SHA-256 over the SHA-256 of each matching file in path order; empty when
/// nothing matches, as on GitHub.
fn hash_files(args: &[Value], scope: &Scope) -> Result<Value> {
    let Some(workspace) = &scope.workspace else {
        bail!("hashFiles() isn't available here");
    };
    let mut builder = GlobSetBuilder::new();
    for pattern in args {
        let pattern = pattern.to_interpolated_string();
        builder.add(Glob::new(&pattern).with_context(|| format!("bad pattern `{pattern}`"))?);
    }
    let globs = builder.build()?;
    let mut files: Vec<_> = WalkDir::new(workspace)
        .into_iter()
        .filter_entry(|entry| entry.file_name() != ".git")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .filter_map(|entry| {
            let relative = entry.path().strip_prefix(workspace).ok()?.to_path_buf();
            globs.is_match(&relative).then_some(relative)
        })
        .collect();
    files.sort();
    if files.is_empty() {
        return Ok(Value::String(String::new()));
    }
    let mut outer = Sha256::new();
    for file in files {
        let bytes = std::fs::read(workspace.join(&file))?;
        outer.update(Sha256::digest(&bytes));
    }
    Ok(Value::String(hex::encode(outer.finalize())))
}

pub(crate) fn to_json(value: &Value) -> serde_json::Value {
    match value {
        Value::Null => serde_json::Value::Null,
        Value::Bool(b) => serde_json::Value::Bool(*b),
        Value::Number(n) => serde_json::Number::from_f64(*n)
            .map_or(serde_json::Value::Null, serde_json::Value::Number),
        Value::String(s) => serde_json::Value::String(s.clone()),
        Value::Array(items) => serde_json::Value::Array(items.iter().map(to_json).collect()),
        Value::Object(map) => {
            serde_json::Value::Object(map.iter().map(|(k, v)| (k.clone(), to_json(v))).collect())
        }
    }
}

pub fn from_json(value: &serde_json::Value) -> Value {
    match value {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => Value::Number(n.as_f64().unwrap_or(f64::NAN)),
        serde_json::Value::String(s) => Value::String(s.clone()),
        serde_json::Value::Array(items) => Value::Array(items.iter().map(from_json).collect()),
        serde_json::Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), from_json(v)))
                .collect::<BTreeMap<_, _>>(),
        ),
    }
}
