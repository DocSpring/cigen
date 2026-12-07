//! `cigen analyze`: a linter for CI best practices. It reads a repository's CI (GitHub
//! workflows today), runs every rule in `analyze/rules/` over it, and reports each finding with
//! its evidence, the edits that fix it, a prompt for an agent, and commands that check the fix.
//! Coding agents are its first readers: `--format json` is a stable contract (`SCHEMA`).

pub mod baseline;
mod edits;
mod eval;
mod facts;
mod findings;
mod positions;
pub mod rule;
mod text;

pub use edits::Edit;
pub use findings::{Evidence, Finding};
pub use text::render as render_text;

use anyhow::{Result, bail};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// The JSON output's version: bumped on any change an agent's parser would notice.
pub const SCHEMA: u32 = 1;

pub struct Options {
    pub root: PathBuf,
    /// Only these rules (ids or aliases); every active rule when empty.
    pub rules: Vec<String>,
    /// Only findings in this file.
    pub path: Option<String>,
    pub baseline: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub cigen: &'static str,
    pub schema: u32,
    pub providers: Vec<String>,
    pub rules: Vec<String>,
    /// Rules that didn't run, and why (they need history or `--online`, not built yet).
    pub skipped_rules: Vec<Skipped>,
    /// Workflow files cigen couldn't parse, so no rule saw them.
    pub unreadable: Vec<facts::Unreadable>,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Serialize)]
pub struct Skipped {
    pub rule: String,
    pub reason: String,
}

pub fn analyze(options: &Options) -> Result<Report> {
    analyze_rules(rule::all()?, options)
}

/// [`analyze`] with these rules instead of cigen's own (the rule tests change one).
pub fn analyze_rules(all: Vec<rule::Rule>, options: &Options) -> Result<Report> {
    for wanted in &options.rules {
        if !all
            .iter()
            .any(|r| &r.id == wanted || r.aliases.contains(wanted))
        {
            let ids: Vec<&str> = all.iter().map(|r| r.id.as_str()).collect();
            bail!("no rule `{wanted}`; the rules are {}", ids.join(", "));
        }
    }
    let selected: Vec<&rule::Rule> = all
        .iter()
        .filter(|r| r.status == rule::Status::Active)
        .filter(|r| {
            options.rules.is_empty()
                || options
                    .rules
                    .iter()
                    .any(|w| &r.id == w || r.aliases.contains(w))
        })
        .collect();
    let (repo, workflows, unreadable) = facts::read(&options.root)?;
    let mut skipped = Vec::new();
    let mut found = Vec::new();
    let mut ran = Vec::new();
    for rule in selected {
        if rule.detection != rule::Detection::Static {
            skipped.push(Skipped {
                rule: rule.id.clone(),
                reason: "it needs git or run history, which this cigen doesn't read yet".into(),
            });
            continue;
        }
        ran.push(rule.id.clone());
        found.extend(findings::run(rule, &repo, &workflows)?);
    }
    if let Some(path) = &options.path {
        found.retain(|finding| finding.evidence.iter().any(|e| &e.file == path));
    }
    let accepted = match &options.baseline {
        Some(path) => baseline::read(path)?,
        None => Default::default(),
    };
    for finding in &mut found {
        finding.new = !accepted.contains(&(finding.id.clone(), finding.version));
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(Report {
        cigen: env!("CARGO_PKG_VERSION"),
        schema: SCHEMA,
        providers: vec!["github".into()],
        rules: ran,
        skipped_rules: skipped,
        unreadable,
        findings: found,
    })
}

/// Applies `finding`'s edits to the files under `root`, pinning actions with `resolve`.
/// Returns the files it changed; an edit it can't place stops it before any file is written.
pub fn fix(root: &Path, finding: &Finding, resolve: edits::Resolve) -> Result<Vec<String>> {
    let mut changed: std::collections::BTreeMap<String, String> = Default::default();
    for edit in &finding.edits {
        let text = match changed.get(&edit.file) {
            Some(text) => text.clone(),
            None => std::fs::read_to_string(root.join(&edit.file))?,
        };
        let Some(next) = edits::apply(&text, edit, Some(resolve))? else {
            bail!(
                "{}: cigen can't place this edit in {}; follow its prompt instead",
                finding.id,
                edit.file
            );
        };
        changed.insert(edit.file.clone(), next);
    }
    for (file, text) in &changed {
        std::fs::write(root.join(file), text)?;
    }
    Ok(changed.into_keys().collect())
}
