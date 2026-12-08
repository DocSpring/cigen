//! Where each node of a YAML document is, by its path (`jobs`, `test`, `steps`, `2`, `with`):
//! the evidence a finding points at, and where an edit goes. Read from saphyr's events, which
//! carry spans, so comments and layout are never lost (serde_yaml has no positions).

use anyhow::{Context, Result};
use saphyr_parser::{Event, Parser};
use std::collections::BTreeMap;

/// One step of a path: a mapping key or a sequence index.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Seg {
    Key(String),
    Index(usize),
}

/// A node's place in the document. Lines are 1-indexed, columns 0-indexed, both in characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Node {
    /// Where the node starts (for a mapping entry's value, the value; see `key_line`).
    pub line: usize,
    pub col: usize,
    /// Where it ends: the character after its last one.
    pub end_line: usize,
    pub end_index: usize,
    pub start_index: usize,
    /// For a mapping entry, where its key is; for a sequence item, where the item starts.
    pub key_line: usize,
    pub key_col: usize,
    /// `{…}` or `[…]` rather than block style: an edit can't place lines inside one.
    pub flow: bool,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Scalar,
    Mapping,
    Sequence,
}

/// Every node of the document's first mapping or sequence, by path; the root's path is empty.
pub fn index(text: &str) -> Result<BTreeMap<Vec<Seg>, Node>> {
    let chars: Vec<char> = text.chars().collect();
    let mut nodes = BTreeMap::new();
    // Open collections: the path of each, whether a mapping expects a key next, and the next
    // sequence index; the key just read; where that key was.
    struct Open {
        path: Vec<Seg>,
        mapping: bool,
        key_next: bool,
        next_index: usize,
        key: Option<(String, usize, usize)>,
    }
    let mut open: Vec<Open> = Vec::new();
    // A started collection's path and its start, finished at its end event.
    let mut started: Vec<(Vec<Seg>, Node)> = Vec::new();
    for event in Parser::new_from_str(text) {
        let (event, span) = event.context("parsing YAML")?;
        let line = span.start.line();
        let col = span.start.col();
        let starts = matches!(
            event,
            Event::Scalar(..)
                | Event::Alias(_)
                | Event::MappingStart(..)
                | Event::SequenceStart(..)
        );
        // Where this node sits, or `None` when it's a mapping key (or the document's root).
        let mut place: Option<(Vec<Seg>, usize, usize)> = None;
        if starts {
            match open.last_mut() {
                Some(parent) if parent.mapping && parent.key_next => {
                    parent.key_next = false;
                    if let Event::Scalar(key, ..) = &event {
                        parent.key = Some((key.to_string(), line, col));
                    }
                }
                Some(parent) if parent.mapping => {
                    parent.key_next = true;
                    if let Some((key, key_line, key_col)) = parent.key.take() {
                        let mut path = parent.path.clone();
                        path.push(Seg::Key(key));
                        place = Some((path, key_line, key_col));
                    }
                }
                Some(parent) => {
                    let mut path = parent.path.clone();
                    path.push(Seg::Index(parent.next_index));
                    parent.next_index += 1;
                    place = Some((path, line, col));
                }
                None => place = Some((Vec::new(), line, col)),
            }
        }
        let node = |kind, key_line, key_col| Node {
            line,
            col,
            end_line: span.end.line(),
            end_index: span.end.index(),
            start_index: span.start.index(),
            key_line,
            key_col,
            flow: matches!(chars.get(span.start.index()), Some('{' | '[')),
            kind,
        };
        match event {
            Event::Scalar(..) | Event::Alias(_) => {
                if let Some((path, key_line, key_col)) = place {
                    nodes.insert(path, node(Kind::Scalar, key_line, key_col));
                }
            }
            Event::MappingStart(..) | Event::SequenceStart(..) => {
                let mapping = matches!(event, Event::MappingStart(..));
                let (path, key_line, key_col) = place.unwrap_or_default();
                let kind = if mapping {
                    Kind::Mapping
                } else {
                    Kind::Sequence
                };
                started.push((path.clone(), node(kind, key_line, key_col)));
                open.push(Open {
                    path,
                    mapping,
                    key_next: true,
                    next_index: 0,
                    key: None,
                });
            }
            Event::MappingEnd | Event::SequenceEnd => {
                open.pop();
                if let Some((path, mut node)) = started.pop() {
                    node.end_line = span.start.line();
                    node.end_index = span.start.index();
                    nodes.insert(path, node);
                }
                // Only the first document counts, as GitHub reads one.
                if open.is_empty() {
                    break;
                }
            }
            _ => {}
        }
    }
    Ok(nodes)
}

#[cfg(test)]
#[path = "positions_tests.rs"]
mod tests;
