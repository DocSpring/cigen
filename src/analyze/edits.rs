//! Applying a finding's edits to a YAML file without losing its comments or layout: each edit
//! changes or adds whole lines, placed by [`super::positions`]. An edit cigen can't place
//! exactly (a flow mapping, a key that isn't a scalar, a missing sequence item) is declined,
//! and the finding keeps its prompt for an agent instead.

use super::positions::{Kind, Node, Seg, index};
use super::rule::EditOp;
use anyhow::{Result, bail};
use serde::Serialize;
use serde_yaml::Value;
use std::collections::BTreeMap;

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

/// `text` with `edit` applied, or `None` when it can't be placed exactly.
pub fn apply(text: &str, edit: &Edit, resolve: Option<Resolve>) -> Result<Option<String>> {
    // A document saphyr can't index (stricter than GitHub in a few layouts) takes no edits.
    let Ok(nodes) = index(text) else {
        return Ok(None);
    };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    Ok(match edit.op {
        EditOp::Set => set(text, &lines, &nodes, edit),
        EditOp::Remove => remove(&lines, &nodes, &edit.segs),
        EditOp::Pin => match resolve {
            Some(resolve) => pin(text, &nodes, &edit.segs, resolve)?,
            None => None,
        },
    })
}

fn set(
    text: &str,
    lines: &[&str],
    nodes: &BTreeMap<Vec<Seg>, Node>,
    edit: &Edit,
) -> Option<String> {
    let value = edit.value.as_ref()?;
    if let Some(node) = nodes.get(&edit.segs) {
        // An existing scalar takes the new scalar in place.
        if node.kind != Kind::Scalar || matches!(value, Value::Mapping(_) | Value::Sequence(_)) {
            return None;
        }
        let rendered = serde_yaml::to_string(value).ok()?;
        return Some(splice(
            text,
            node.start_index,
            node.end_index,
            rendered.trim_end(),
        ));
    }
    // The nearest block mapping that exists, and the keys still missing under it.
    let mut at = edit.segs.len();
    let parent = loop {
        at = at.checked_sub(1)?;
        if let Some(node) = nodes.get(&edit.segs[..at]) {
            break node;
        }
    };
    if parent.kind != Kind::Mapping || parent.flow {
        return None;
    }
    let mut nested = value.clone();
    for seg in edit.segs[at + 1..].iter().rev() {
        let Seg::Key(key) = seg else { return None };
        let mut mapping = serde_yaml::Mapping::new();
        mapping.insert(Value::String(key.clone()), nested);
        nested = Value::Mapping(mapping);
    }
    let Seg::Key(first) = &edit.segs[at] else {
        return None;
    };
    let mut entry = serde_yaml::Mapping::new();
    entry.insert(Value::String(first.clone()), nested);
    let children = children(nodes, &edit.segs[..at]);
    let indent = children.first()?.1.key_col;
    let rendered: String = serde_yaml::to_string(&Value::Mapping(entry))
        .ok()?
        .lines()
        .map(|line| format!("{}{line}\n", " ".repeat(indent)))
        .collect();
    let line = match edit
        .before
        .as_ref()
        .and_then(|key| children.iter().find(|(k, _)| k == key))
    {
        Some((_, sibling)) => sibling.key_line - 1,
        None => end_of_entry(lines, children.last()?.1, indent),
    };
    let mut out: String = lines[..line].concat();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&rendered);
    out.push_str(&lines[line..].concat());
    Some(out)
}

fn remove(lines: &[&str], nodes: &BTreeMap<Vec<Seg>, Node>, segs: &[Seg]) -> Option<String> {
    let node = nodes.get(segs)?;
    let parent_segs = &segs[..segs.len().checked_sub(1)?];
    let parent = nodes.get(parent_segs)?;
    if node.kind != Kind::Scalar || parent.kind != Kind::Mapping || parent.flow {
        return None;
    }
    // The only key of a mapping goes with its parent key, so no empty `with:` is left behind.
    let siblings = children(nodes, parent_segs);
    if siblings.len() == 1 && matches!(parent_segs.last(), Some(Seg::Key(_))) {
        let (first, last) = (parent.key_line, node.end_line);
        return Some(cut(lines, first, last));
    }
    // The entry's key must start its line, so removing whole lines removes only it.
    let key_line = lines.get(node.key_line - 1)?;
    if key_line.chars().take(node.key_col).any(|c| c != ' ') {
        return None;
    }
    Some(cut(lines, node.key_line, node.end_line))
}

fn pin(
    text: &str,
    nodes: &BTreeMap<Vec<Seg>, Node>,
    segs: &[Seg],
    resolve: Resolve,
) -> Result<Option<String>> {
    let Some(node) = nodes.get(segs) else {
        return Ok(None);
    };
    let uses: String = text
        .chars()
        .skip(node.start_index)
        .take(node.end_index - node.start_index)
        .collect();
    let uses = uses.trim_matches(|c| c == '\'' || c == '"');
    let Some((name, reference)) = uses.split_once('@') else {
        return Ok(None);
    };
    let commit = resolve(uses)?;
    if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("`{uses}` resolved to `{commit}`, not a commit");
    }
    let replaced = splice(
        text,
        node.start_index,
        node.end_index,
        &format!("{name}@{commit}"),
    );
    // Keep the ref readable, as a comment, unless the line has one already.
    let lines: Vec<&str> = replaced.split_inclusive('\n').collect();
    let line = lines[node.line - 1];
    if line.contains(" #") {
        return Ok(Some(replaced));
    }
    let commented = format!("{} # {reference}\n", line.trim_end_matches('\n'));
    let mut out = lines[..node.line - 1].concat();
    out.push_str(&commented);
    out.push_str(&lines[node.line..].concat());
    Ok(Some(out))
}

/// The direct children of the mapping at `parent`, with their keys, in document order.
fn children<'a>(nodes: &'a BTreeMap<Vec<Seg>, Node>, parent: &[Seg]) -> Vec<(String, &'a Node)> {
    let mut found: Vec<(String, &Node)> = nodes
        .iter()
        .filter(|(path, _)| path.len() == parent.len() + 1 && path.starts_with(parent))
        .filter_map(|(path, node)| match path.last() {
            Some(Seg::Key(key)) => Some((key.clone(), node)),
            _ => None,
        })
        .collect();
    found.sort_by_key(|(_, node)| node.start_index);
    found
}

/// The 0-indexed line after the last line of the entry starting at `last`, whose siblings are
/// indented `indent`: lines indented deeper, and an indentless sequence's `- ` lines, belong
/// to it; trailing blank lines and comments don't.
fn end_of_entry(lines: &[&str], last: &Node, indent: usize) -> usize {
    let mut end = last.key_line;
    for (at, line) in lines.iter().enumerate().skip(last.key_line) {
        let trimmed = line.trim_start();
        if trimmed.trim().is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let depth = line.len() - trimmed.len();
        if depth > indent || (depth == indent && trimmed.starts_with("- ")) {
            end = at + 1;
        } else {
            break;
        }
    }
    end
}

/// `lines` without lines `first..=last` (1-indexed).
fn cut(lines: &[&str], first: usize, last: usize) -> String {
    let mut out = lines[..first - 1].concat();
    out.push_str(&lines[last.min(lines.len())..].concat());
    out
}

/// `text` with the characters `start..end` replaced.
fn splice(text: &str, start: usize, end: usize, with: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out: String = chars[..start].iter().collect();
    out.push_str(with);
    out.extend(&chars[end..]);
    out
}

#[cfg(test)]
#[path = "edits_tests.rs"]
mod tests;
