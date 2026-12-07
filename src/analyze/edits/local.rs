//! Big workflows: an edit inside one job is placed and checked ([`super::apply`], safety net and
//! all) on a document holding only that job, `jobs:` and the job's own lines, then spliced back.
//! Every other line is unchanged, so the whole file parses to the original with the edit applied
//! exactly when that small document does, and a report on a workflow with a thousand jobs costs
//! a thousand small checks rather than a thousand whole-file parses.
//!
//! That holds only when a job's lines mean the same wherever they sit, so a file is split only
//! when nothing can reach across jobs: no anchors or aliases, no CRLF, a block `jobs:` mapping
//! whose keys each start a line at one column, and no line of a job indented less than its key.
//! Anything else is edited as a whole, as before.

use super::super::positions::{self, Kind, Seg};
use super::{Edit, Resolve, apply};
use anyhow::Result;
use saphyr_parser::{Event, Parser};
use std::sync::Arc;

/// A workflow's text, cut at its jobs where that's safe. Cloning it is cheap.
#[derive(Debug, Clone)]
pub enum Text {
    Split(Split),
    Whole(Arc<str>),
}

/// `head`, each job's lines (whole lines, each ending in `\n`) and `tail`: joined, the text.
#[derive(Debug, Clone)]
pub struct Split {
    head: Arc<str>,
    jobs: Vec<(String, Arc<str>)>,
    tail: Arc<str>,
}

const PREFIX: &str = "jobs:\n";

impl Text {
    pub fn new(text: &str) -> Self {
        split(text).map_or_else(|| Self::Whole(text.into()), Self::Split)
    }

    pub fn text(&self) -> String {
        match self {
            Self::Whole(text) => text.to_string(),
            Self::Split(split) => {
                let mut out = split.head.to_string();
                for (_, lines) in &split.jobs {
                    out.push_str(lines);
                }
                out.push_str(&split.tail);
                out
            }
        }
    }

    /// Applies `edit`; `false` when [`apply`] declines it, leaving the text as it was.
    pub fn apply(&mut self, edit: &Edit, resolve: Option<Resolve>) -> Result<bool> {
        if let Self::Split(split) = self
            && let Some(index) = split.job_of(edit)
        {
            let mini = format!("{PREFIX}{}", split.jobs[index].1);
            let Some(placed) = apply(&mini, edit, resolve)? else {
                return Ok(false);
            };
            // A change outside the job (an emptied `jobs:` removed, say) goes the long way.
            if let Some(lines) = placed.strip_prefix(PREFIX)
                && (lines.is_empty() || lines.ends_with('\n'))
            {
                split.jobs[index].1 = lines.into();
                return Ok(true);
            }
        }
        let Some(placed) = apply(&self.text(), edit, resolve)? else {
            return Ok(false);
        };
        *self = Self::new(&placed);
        Ok(true)
    }

    /// The unified diff from `original` to this text, for `file`. When one job's lines changed,
    /// it's worked out on those lines and three either side, which is the same diff.
    pub fn diff(&self, original: &Self, file: &str) -> String {
        let (old, new, before) = match (original, self) {
            (Self::Split(a), Self::Split(b)) => {
                window(a, b).unwrap_or_else(|| (original.text(), self.text(), 0))
            }
            _ => (original.text(), self.text(), 0),
        };
        let diff = similar::TextDiff::from_lines(&old, &new)
            .unified_diff()
            .header(&format!("a/{file}"), &format!("b/{file}"))
            .to_string();
        if before == 0 {
            return diff;
        }
        diff.split_inclusive('\n')
            .map(|line| shift(line, before))
            .collect()
    }
}

impl Split {
    /// The job `edit` changes something inside of, when it's one this split holds.
    fn job_of(&self, edit: &Edit) -> Option<usize> {
        match edit.segs.as_slice() {
            [Seg::Key(jobs), Seg::Key(job), _, ..] if jobs == "jobs" => {
                self.jobs.iter().position(|(id, _)| id == job)
            }
            _ => None,
        }
    }
}

fn split(text: &str) -> Option<Split> {
    if text.contains('\r') || has_anchors(text)? {
        return None;
    }
    let nodes = positions::index(text).ok()?;
    let jobs_node = nodes.get(&[Seg::Key("jobs".into())][..])?;
    if jobs_node.kind != Kind::Mapping || jobs_node.flow {
        return None;
    }
    let mut keys: Vec<(usize, usize, String)> = nodes
        .iter()
        .filter_map(|(path, node)| match path.as_slice() {
            [Seg::Key(jobs), Seg::Key(job)] if jobs == "jobs" => {
                Some((node.key_line, node.key_col, job.clone()))
            }
            _ => None,
        })
        .collect();
    keys.sort();
    let col = keys.first()?.1;
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let starts_line = |line: usize, col: usize| lines[line - 1].chars().take(col).all(|c| c == ' ');
    if col == 0
        || keys
            .iter()
            .any(|(line, c, _)| *c != col || !starts_line(*line, col))
    {
        return None;
    }
    // The jobs mapping ends at the next token: a top-level key at column 0, or the end.
    let chars: Vec<char> = text.chars().collect();
    let end = if jobs_node.end_index >= chars.len() {
        lines.len()
    } else {
        let before: String = chars[..jobs_node.end_index].iter().collect();
        if !before.ends_with('\n') {
            return None;
        }
        before.matches('\n').count()
    };
    let mut jobs = Vec::new();
    for (i, (line, _, id)) in keys.iter().enumerate() {
        let last = keys.get(i + 1).map_or(end, |next| next.0 - 1);
        let block = &lines[line - 1..last];
        let shallow = |l: &&str| {
            let trimmed = l.trim_start_matches(' ');
            !trimmed.trim().is_empty() && !trimmed.starts_with('#') && l.len() - trimmed.len() < col
        };
        if block.iter().any(shallow) || !block.last()?.ends_with('\n') {
            return None;
        }
        jobs.push((id.clone(), block.concat().into()));
    }
    Some(Split {
        head: lines[..keys[0].0 - 1].concat().into(),
        jobs,
        tail: lines[end..].concat().into(),
    })
}

/// Whether any node has an anchor or is an alias; `None` when the text doesn't parse.
fn has_anchors(text: &str) -> Option<bool> {
    for event in Parser::new_from_str(text) {
        let (event, _) = event.ok()?;
        match event {
            Event::Alias(_) => return Some(true),
            Event::Scalar(_, _, anchor, _)
            | Event::SequenceStart(anchor, _)
            | Event::MappingStart(anchor, _)
                if anchor != 0 =>
            {
                return Some(true);
            }
            _ => {}
        }
    }
    Some(false)
}

/// The changed job's lines with up to three on either side, before and after, and how many
/// lines come before them; `None` unless exactly one job changed.
fn window(a: &Split, b: &Split) -> Option<(String, String, usize)> {
    if a.head != b.head || a.tail != b.tail || a.jobs.len() != b.jobs.len() {
        return None;
    }
    let changed: Vec<usize> = (0..a.jobs.len())
        .filter(|&i| a.jobs[i].1 != b.jobs[i].1)
        .collect();
    let [i] = changed[..] else { return None };
    let before: Vec<&str> = std::iter::once(&*a.head)
        .chain(a.jobs[..i].iter().map(|(_, lines)| &**lines))
        .rev()
        .flat_map(|part| part.split_inclusive('\n').rev())
        .take(3)
        .collect();
    let after: Vec<&str> = a.jobs[i + 1..]
        .iter()
        .map(|(_, lines)| &**lines)
        .chain(std::iter::once(&*a.tail))
        .flat_map(|part| part.split_inclusive('\n'))
        .take(3)
        .collect();
    let lead: String = before.iter().rev().copied().collect();
    let trail = after.concat();
    let count = |part: &str| part.matches('\n').count();
    let skipped = count(&a.head)
        + a.jobs[..i]
            .iter()
            .map(|(_, lines)| count(lines))
            .sum::<usize>()
        - before.len();
    Some((
        format!("{lead}{}{trail}", a.jobs[i].1),
        format!("{lead}{}{trail}", b.jobs[i].1),
        skipped,
    ))
}

/// A hunk header `@@ -a,b +c,d @@` moved down `by` lines; any other line as it is.
fn shift(line: &str, by: usize) -> String {
    let Some(rest) = line.strip_prefix("@@ -") else {
        return line.to_string();
    };
    let Some((ranges, tail)) = rest.split_once(" @@") else {
        return line.to_string();
    };
    let moved: Vec<String> = ranges
        .split(' ')
        .map(|range| {
            let range = range.trim_start_matches('+');
            let (start, len) = range
                .split_once(',')
                .map_or((range, None), |(s, l)| (s, Some(l)));
            let start = start
                .parse::<usize>()
                .map_or_else(|_| start.to_string(), |n| (n + by).to_string());
            len.map_or(start.clone(), |len| format!("{start},{len}"))
        })
        .collect();
    format!(
        "@@ -{} +{} @@{tail}",
        moved[0],
        moved.get(1).cloned().unwrap_or_default()
    )
}

#[cfg(test)]
#[path = "local_tests.rs"]
mod tests;
