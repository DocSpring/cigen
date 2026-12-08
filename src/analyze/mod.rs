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
mod safe_file;
pub mod text;

pub use edits::Edit;
pub use findings::{Evidence, Finding};
pub use text::render as render_text;

use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// The JSON output's version: bumped on any change an agent's parser would notice.
pub const SCHEMA: u32 = 1;

pub struct Options {
    pub root: PathBuf,
    /// Only these rules (ids or aliases); every active rule when empty.
    pub rules: Vec<String>,
    /// Only findings in this file (relative to the root, `./` or absolute under it).
    pub path: Option<String>,
    /// Only these findings, by id.
    pub findings: Vec<String>,
    pub baseline: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub cigen: &'static str,
    pub schema: u32,
    pub providers: Vec<String>,
    pub rules: Vec<String>,
    /// The workflow files it read.
    pub workflows: Vec<String>,
    /// Rules that didn't run, and why (they need history or `--online`, not built yet).
    pub skipped_rules: Vec<Skipped>,
    /// Workflow files cigen couldn't parse, so no rule saw them.
    pub unreadable: Vec<facts::Unreadable>,
    /// Files cigen's position parser couldn't read (stricter than GitHub's in a few layouts):
    /// their findings point at line 1 and carry no edits.
    pub unplaced: Vec<String>,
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
    let facts::Read {
        repo,
        files: read,
        workflows,
        unreadable,
    } = facts::read(&options.root)?;
    let path = options
        .path
        .as_deref()
        .map(|path| normalise(&options.root, path))
        .transpose()?;
    if let Some(path) = &path
        && !read.contains(path)
    {
        bail!(
            "--path {} names no workflow file; cigen read {}",
            text::escape(path),
            list_or_none(&read)
        );
    }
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
    if let Some(path) = &path {
        found.retain(|finding| finding.evidence.iter().any(|e| &e.file == path));
    }
    if !options.findings.is_empty() {
        found.retain(|finding| options.findings.contains(&finding.id));
    }
    let accepted = match &options.baseline {
        Some(path) => {
            let ids: Vec<String> = all.iter().map(|rule| rule.id.clone()).collect();
            baseline::read(&options.root, path, &ids)?
        }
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
        workflows: read,
        skipped_rules: skipped,
        unplaced: workflows
            .iter()
            .filter(|w| !w.positions)
            .map(|w| w.file.clone())
            .collect(),
        unreadable,
        findings: found,
    })
}

/// Applies `finding`'s edits to the files under `root`, pinning actions with `resolve`.
/// Returns the files it changed; an edit it can't place stops it before any file is written.
pub fn fix(root: &Path, finding: &Finding, resolve: edits::Resolve) -> Result<Vec<String>> {
    let mut files = Fixes::default();
    files.add(root, finding, resolve)?;
    files.write(root)
}

/// Fixes collected file by file, written together once every one is placed, so a fix that
/// can't be placed leaves no file half-changed.
#[derive(Default)]
pub struct Fixes {
    texts: std::collections::BTreeMap<String, edits::Text>,
}

impl Fixes {
    /// Places `finding`'s edits on the files as fixed so far; if one can't be placed, none of
    /// this finding's are, and the error says why.
    pub fn add(&mut self, root: &Path, finding: &Finding, resolve: edits::Resolve) -> Result<()> {
        if finding.edits.is_empty() {
            bail!(
                "{}: it has no edits cigen can place; follow its prompt instead",
                finding.id
            );
        }
        let mut next = self.texts.clone();
        for edit in &finding.edits {
            if !facts::writable(root, &edit.file) {
                bail!(
                    "{}: {} isn't a regular file inside the repository",
                    finding.id,
                    edit.file
                );
            }
            let text = match next.entry(edit.file.clone()) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    // As the workflow was read: never through a link swapped in since the
                    // check above, and at most the size limit.
                    let path = root.join(&edit.file);
                    let bytes = safe_file::read(&path, facts::MAX_BYTES).map_err(|error| {
                        anyhow::anyhow!("{}: {}: {error}", finding.id, edit.file)
                    })?;
                    let text = String::from_utf8(bytes).map_err(|_| {
                        anyhow::anyhow!("{}: {} isn't UTF-8 text", finding.id, edit.file)
                    })?;
                    entry.insert(edits::Text::new(&text))
                }
            };
            if !text
                .apply(edit, Some(resolve))
                .with_context(|| finding.id.clone())?
            {
                bail!(
                    "{}: cigen can't place an edit in {}; follow its prompt instead",
                    finding.id,
                    edit.file
                );
            }
        }
        self.texts = next;
        Ok(())
    }

    /// Writes every changed file, and returns them.
    pub fn write(self, root: &Path) -> Result<Vec<String>> {
        for (file, text) in &self.texts {
            // Renamed over the file: a link or hard link swapped in since it was checked is
            // replaced, never written through.
            safe_file::replace(root, &root.join(file), &text.text())
                .with_context(|| format!("writing {file}"))?;
        }
        Ok(self.texts.into_keys().collect())
    }
}

/// `path` as the report names files: `/`-separated from the root, without `./`.
fn normalise(root: &Path, path: &str) -> Result<String> {
    let given = Path::new(path);
    let relative = if given.is_absolute() {
        let real_root = root.canonicalize()?;
        let real = given.canonicalize().unwrap_or_else(|_| given.to_path_buf());
        real.strip_prefix(&real_root)
            .map(Path::to_path_buf)
            .map_err(|_| {
                anyhow::anyhow!(
                    "--path {} isn't inside {}",
                    text::escape(path),
                    root.display()
                )
            })?
    } else {
        given.to_path_buf()
    };
    let parts: Vec<String> = relative
        .components()
        .filter(|part| !matches!(part, std::path::Component::CurDir))
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    Ok(parts.join("/"))
}

fn list_or_none(files: &[String]) -> String {
    if files.is_empty() {
        "no workflow files".into()
    } else {
        files.join(", ")
    }
}
