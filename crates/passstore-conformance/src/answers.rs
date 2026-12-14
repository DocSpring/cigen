//! What a store's answers must look like (DIRECTION.md, "The protocol"), checked as they're read.

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::collections::BTreeSet;

use crate::client::Pass;

/// The passes of a lookup's answer, checked: an object whose `passed` lists objects with string
/// `key`, `scope` (`trusted` or `ref`), `sha` and `ref`, and optional `run_url`, `recorded_at`
/// and `cigen_version`, each a string or a number; each key at most once, and only keys that
/// were asked.
pub(crate) fn passes(text: &str, asked: &[&str]) -> Result<Vec<Pass>> {
    let value: Value = serde_json::from_str(text)
        .with_context(|| format!("a lookup's 200 isn't JSON: {text:.200}"))?;
    let Some(passed) = value["passed"].as_array() else {
        bail!("a lookup's answer has no `passed` list: {text:.200}");
    };
    let mut seen = BTreeSet::new();
    let mut passes = Vec::new();
    for pass in passed {
        let field = |name: &str| {
            pass[name]
                .as_str()
                .map(String::from)
                .with_context(|| format!("a pass's `{name}` must be a string: {pass}"))
        };
        let key = field("key")?;
        ensure!(
            asked.contains(&key.as_str()),
            "the answer has a key nobody asked about: {key}"
        );
        ensure!(seen.insert(key.clone()), "the answer lists {key} twice");
        let scope = field("scope")?;
        ensure!(
            scope == "trusted" || scope == "ref",
            "a pass's scope is {scope:?}"
        );
        // cigen reads a number as its text (the reference store's `recorded_at` is a counter).
        for optional in ["run_url", "recorded_at", "cigen_version"] {
            let value = &pass[optional];
            let fine = value.is_null() || value.is_string() || value.is_number();
            ensure!(
                fine,
                "a pass's `{optional}` is {value}, not a string or a number"
            );
        }
        passes.push(Pass {
            key,
            scope,
            sha: field("sha")?,
            git_ref: field("ref")?,
        });
    }
    Ok(passes)
}

/// Checks a record's 2xx answer: no body, an object without `recorded`, or `recorded: true`.
/// `recorded: false` (a store over quota) is a conforming answer, but the cases need the pass.
pub(crate) fn recorded(text: &str) -> Result<()> {
    if text.trim().is_empty() {
        return Ok(());
    }
    let value: Value = serde_json::from_str(text)
        .with_context(|| format!("a record's answer isn't JSON: {text:.200}"))?;
    ensure!(
        value.is_object(),
        "a record's answer isn't an object: {text:.200}"
    );
    match &value["recorded"] {
        Value::Null | Value::Bool(true) => Ok(()),
        Value::Bool(false) => {
            bail!("the store didn't keep a record (`recorded: false`): over quota?")
        }
        other => bail!("a record's `recorded` is {other}, not a boolean"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_that_breaks_the_protocol_is_caught() {
        let good = r#"{"passed":[{"key":"a","scope":"trusted","sha":"s","ref":"r"}]}"#;
        assert_eq!(passes(good, &["a"]).unwrap().len(), 1);
        for bad in [
            "not json",
            "{}",
            r#"{"passed":[{"key":"b","scope":"trusted","sha":"s","ref":"r"}]}"#,
            r#"{"passed":[{"key":"a","scope":"main","sha":"s","ref":"r"}]}"#,
            r#"{"passed":[{"key":"a","scope":"ref","ref":"r"}]}"#,
            r#"{"passed":[{"key":"a","scope":"ref","sha":"s","ref":"r","run_url":true}]}"#,
            r#"{"passed":[{"key":"a","scope":"ref","sha":"s","ref":"r"},
                          {"key":"a","scope":"trusted","sha":"s","ref":"r"}]}"#,
        ] {
            assert!(passes(bad, &["a"]).is_err(), "{bad}");
        }
        for fine in ["", "{}", r#"{"recorded":true}"#] {
            assert!(recorded(fine).is_ok(), "{fine}");
        }
        for bad in ["[]", "x", r#"{"recorded":"yes"}"#, r#"{"recorded":false}"#] {
            assert!(recorded(bad).is_err(), "{bad}");
        }
    }
}
