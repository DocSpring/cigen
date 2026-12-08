//! Applying a finding's edits to a YAML file without losing its comments or layout: each edit
//! changes or adds whole lines, placed by [`super::positions`] ([`place`]). Every placed edit is
//! then checked ([`check`]): the new text must parse to exactly the original document with the
//! edit applied, so an edit can't change anything else (a block scalar, a neighbouring step, an
//! anchor's other uses). An edit that fails the check, or that cigen can't place exactly (a flow
//! mapping, a file with CRLF line endings), is declined, and the finding keeps its prompt for an
//! agent instead.

mod check;
mod local;
mod place;

pub use local::Text;

use super::positions::Seg;
use super::rule::EditOp;
use anyhow::{Result, bail};
use serde::Serialize;
use serde_yaml::Value;

/// One rendered edit, as the JSON output gives it: the file, the full path, the value. The value
/// stays YAML, whose mappings keep the rule file's order: a `serde_json::Map` would sort or keep
/// order depending on whether a crate in the build turns on `preserve_order`.
#[derive(Debug, Clone, Serialize)]
pub struct Edit {
    pub op: EditOp,
    pub file: String,
    pub path: Vec<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(skip)]
    pub segs: Vec<Seg>,
}

/// Resolves an action's `uses:` text to the commit it names now, for a `pin` edit.
pub type Resolve<'a> = &'a dyn Fn(&str) -> Result<String>;

/// `text` with `edit` applied, or `None` when cigen can't place it exactly or the result would
/// change more than the edit. A `pin` without `resolve` is `None` too.
pub fn apply(text: &str, edit: &Edit, resolve: Option<Resolve>) -> Result<Option<String>> {
    // Lines are split on `\n` and inserted with `\n`; a CRLF file would be left mixed.
    if text.contains('\r') {
        return Ok(None);
    }
    let Ok(original) = serde_yaml::from_str::<Value>(text) else {
        return Ok(None);
    };
    // The value a pin writes: the action at its commit now.
    let pinned = match edit.op {
        EditOp::Pin => {
            let Some(resolve) = resolve else {
                return Ok(None);
            };
            let Some(uses) = check::get(&original, &edit.segs).and_then(Value::as_str) else {
                return Ok(None);
            };
            let Some((name, _)) = uses.split_once('@') else {
                return Ok(None);
            };
            let commit = resolve(uses)?;
            if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
                bail!("`{uses}` resolved to `{commit}`, not a commit");
            }
            Some(format!("{name}@{commit}"))
        }
        _ => None,
    };
    let Some(placed) = place::place(text, edit, pinned.as_deref()) else {
        return Ok(None);
    };
    let Some(expected) = check::expected(&original, edit, pinned.as_deref()) else {
        return Ok(None);
    };
    let matches = serde_yaml::from_str::<Value>(&placed).is_ok_and(|actual| actual == expected);
    Ok(matches.then_some(placed))
}

#[cfg(test)]
mod tests;
