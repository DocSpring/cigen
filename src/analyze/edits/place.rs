//! Where an edit's lines go: found from the parsed positions of the nodes it touches, never by
//! reading indentation, so a block scalar's lines or a comment can't be mistaken for an entry's
//! end. Anything it can't place exactly (a flow collection, a key that doesn't start its line)
//! is `None`; [`super::apply`] then checks what it placed.

use super::Edit;
use crate::analyze::positions::{Kind, Node, Seg, index};
use crate::analyze::rule::EditOp;
use serde_yaml::Value;
use std::collections::BTreeMap;

type Nodes = BTreeMap<Vec<Seg>, Node>;

/// `text` with `edit` placed; `pinned` is the `uses:` value a pin writes.
pub fn place(text: &str, edit: &Edit, pinned: Option<&str>) -> Option<String> {
    let nodes = index(text).ok()?;
    let doc = Doc {
        text,
        chars: text.chars().collect(),
        lines: text.split_inclusive('\n').collect(),
        nodes,
    };
    match edit.op {
        EditOp::Set => doc.set(edit),
        EditOp::Remove => doc.remove(&edit.segs),
        EditOp::Pin => doc.pin(&edit.segs, pinned?),
    }
}

struct Doc<'a> {
    text: &'a str,
    chars: Vec<char>,
    lines: Vec<&'a str>,
    nodes: Nodes,
}

impl Doc<'_> {
    fn set(&self, edit: &Edit) -> Option<String> {
        let value = edit.value.as_ref()?;
        if let Some(node) = self.nodes.get(&edit.segs) {
            // An existing scalar takes the new scalar in place.
            if node.kind != Kind::Scalar || matches!(value, Value::Mapping(_) | Value::Sequence(_))
            {
                return None;
            }
            let rendered = serde_yaml::to_string(value).ok()?;
            return Some(self.splice(node.start_index, node.end_index, rendered.trim_end()));
        }
        // The nearest block mapping that exists, and the keys still missing under it.
        let mut at = edit.segs.len();
        let parent = loop {
            at = at.checked_sub(1)?;
            if let Some(node) = self.nodes.get(&edit.segs[..at]) {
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
        let children = self.children(&edit.segs[..at]);
        let indent = children.first()?.1.key_col;
        // Every sibling's key must start its line, so whole lines are entries; a sequence item's
        // first key may follow its `- `.
        let item = matches!(edit.segs[..at].last(), Some(Seg::Index(_)));
        let lines_ok = children.iter().enumerate().all(|(n, (_, node))| {
            self.starts_line(node) || (n == 0 && item && self.follows_dash(node))
        });
        if !lines_ok {
            return None;
        }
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
            Some((_, sibling)) if self.starts_line(sibling) => sibling.key_line - 1,
            Some(_) => return None,
            None => {
                let (key, last) = children.last()?;
                let mut path = edit.segs[..at].to_vec();
                path.push(Seg::Key(key.clone()));
                self.last_line(&path, last)
            }
        };
        let mut out: String = self.lines[..line].concat();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&rendered);
        out.push_str(&self.lines[line..].concat());
        Some(out)
    }

    fn remove(&self, segs: &[Seg]) -> Option<String> {
        let node = self.nodes.get(segs)?;
        let parent_segs = &segs[..segs.len().checked_sub(1)?];
        let parent = self.nodes.get(parent_segs)?;
        if node.kind != Kind::Scalar || parent.kind != Kind::Mapping || parent.flow {
            return None;
        }
        let last = self.last_line(segs, node);
        // The only key of a mapping goes with its parent key, so no empty `with:` is left behind;
        // both keys must start their lines (`- with:` would take the step's `- ` with it).
        let siblings = self.children(parent_segs);
        if siblings.len() == 1 && matches!(parent_segs.last(), Some(Seg::Key(_))) {
            if !self.starts_line(parent) || !self.starts_line(node) {
                return None;
            }
            return Some(self.cut(parent.key_line, last));
        }
        if !self.starts_line(node) {
            return None;
        }
        Some(self.cut(node.key_line, last))
    }

    fn pin(&self, segs: &[Seg], pinned: &str) -> Option<String> {
        let node = self.nodes.get(segs)?;
        if node.kind != Kind::Scalar || node.line != self.line_of(node.end_index.max(1) - 1) {
            return None;
        }
        let uses: String = self.chars[node.start_index..node.end_index]
            .iter()
            .collect();
        let reference = uses
            .trim_matches(|c| c == '\'' || c == '"')
            .split_once('@')?
            .1
            .to_string();
        // The line, split at the value: what's before it, and what's after it (a comment).
        let line_start: usize = self.lines[..node.line - 1]
            .iter()
            .map(|l| l.chars().count())
            .sum();
        let line: Vec<char> = self.lines[node.line - 1]
            .trim_end_matches('\n')
            .chars()
            .collect();
        let before: String = line[..node.start_index - line_start].iter().collect();
        let after: String = line[node.end_index - line_start..].iter().collect();
        let comment = match after.trim().strip_prefix('#').map(str::trim) {
            None if after.trim().is_empty() => format!(" # {reference}"),
            // Keep a comment that's there: as it is when it names the ref, else after the ref.
            Some(old) if old == reference => format!(" # {old}"),
            Some(old) => format!(" # {reference} # {old}"),
            None => return None,
        };
        let mut out = self.lines[..node.line - 1].concat();
        out.push_str(&format!("{before}{pinned}{comment}\n"));
        out.push_str(&self.lines[node.line..].concat());
        Some(out)
    }

    /// The direct children of the mapping at `parent`, with their keys, in document order.
    fn children(&self, parent: &[Seg]) -> Vec<(String, &Node)> {
        let mut found: Vec<(String, &Node)> = self
            .nodes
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

    /// Whether the node's key (or item) is the first thing on its line, after spaces.
    fn starts_line(&self, node: &Node) -> bool {
        self.lines
            .get(node.key_line - 1)
            .is_some_and(|line| line.chars().take(node.key_col).all(|c| c == ' '))
    }

    /// Whether the node's key follows only spaces and one `- ` on its line: a sequence item's
    /// first key.
    fn follows_dash(&self, node: &Node) -> bool {
        self.lines.get(node.key_line - 1).is_some_and(|line| {
            let lead: String = line.chars().take(node.key_col).collect();
            lead.trim_end().trim_start() == "-"
        })
    }

    /// The 1-indexed last line of the entry at `path`: the line of the last character of the
    /// last scalar in it (a collection's end event sits at the next token, past comments).
    fn last_line(&self, path: &[Seg], node: &Node) -> usize {
        let end = self
            .nodes
            .range(path.to_vec()..)
            .take_while(|(p, _)| p.starts_with(path))
            .filter(|(_, n)| n.kind == Kind::Scalar)
            .map(|(_, n)| self.content_end(n))
            .max()
            .unwrap_or(node.end_index);
        // An empty scalar (a key with no value) ends where it starts.
        self.line_of(end.max(node.start_index + 1).max(1) - 1)
            .max(node.key_line)
    }

    /// Where a scalar's text ends: a block scalar's end mark sits at the next token, past its
    /// trailing blank lines, so step back over whitespace.
    fn content_end(&self, node: &Node) -> usize {
        let mut end = node.end_index.min(self.chars.len());
        while end > node.start_index && self.chars[end - 1].is_whitespace() {
            end -= 1;
        }
        end
    }

    /// The 1-indexed line of the character at `index`.
    fn line_of(&self, index: usize) -> usize {
        self.chars[..index.min(self.chars.len())]
            .iter()
            .filter(|c| **c == '\n')
            .count()
            + 1
    }

    /// The text without lines `first..=last` (1-indexed).
    fn cut(&self, first: usize, last: usize) -> String {
        let mut out = self.lines[..first - 1].concat();
        out.push_str(&self.lines[last.min(self.lines.len())..].concat());
        out
    }

    /// The text with the characters `start..end` replaced.
    fn splice(&self, start: usize, end: usize, with: &str) -> String {
        let mut out: String = self.chars[..start].iter().collect();
        out.push_str(with);
        out.extend(&self.chars[end..]);
        debug_assert!(self.text.chars().count() == self.chars.len());
        out
    }
}
