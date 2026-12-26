//! Which project files a glob matches. Every glob cigen hashes (a job's `inputs`, a group's,
//! a module's, `cigen hash --pattern`) is matched here, so they all mean the same thing. The
//! rules are gitignore's, which err towards matching more:
//!
//! - A glob with no `/` matches at any depth: `*.md` is every Markdown file, and `Cargo.lock`
//!   is every `Cargo.lock`.
//! - A leading `/` (or `./`) anchors it to the project root: `/*.md` is the Markdown files at
//!   the root.
//! - A glob with a `/` elsewhere is matched from the root: `docs/*.md` is the Markdown files
//!   directly in `docs/`, since `*` and `?` stay within one directory.
//! - `**/` matches zero or more directories: `docs/**/*.md` includes `docs/a.md`.
//! - A glob that matches a directory matches every file under it.
//!
//! In a git repository only tracked files count (`git ls-files` with `:(glob)` pathspec magic).
//! Git lists nothing inside a submodule or through a tracked symbolic link: a glob that could
//! reach inside a submodule lists its gitlink ([`gitlinks`]), and one that could reach through a
//! link to a directory lists the files there it matches ([`through_links`]).
//! Outside one, the same rules are applied to the files on disk. Matching too little is a false
//! skip, so both paths are tested against each other (`tests/glob_inputs.rs`).

mod bang;
mod braces;
mod case;
mod checks;
mod disk;
mod gitlinks;
mod snapshot;
mod through_links;

pub use case::CaseCheck;
pub use checks::{
    check_exclude, check_input_pattern, check_matched, check_pattern, check_separators,
};
pub use disk::files_under;
pub use gitlinks::{pins as submodule_pins, unchecked_submodule};
pub use snapshot::Snapshot;
pub(crate) use snapshot::memo as snapshot_memo;
#[cfg(test)]
pub(crate) use snapshot::reads as git_reads;
pub(crate) use snapshot::{
    active as snapshot_active, listing as snapshot_listing, top as snapshot_top,
};

use disk::files_on_disk;

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// The files under `base_dir` that `pattern` matches, relative to `base_dir` and sorted.
pub fn list_files(base_dir: &Path, pattern: &str) -> Result<Vec<PathBuf>> {
    Ok(list(base_dir, pattern, None, None)?.files)
}

/// The files git tracks under `base_dir` that `pattern` matches, sorted, or `None` outside a
/// git repository. Nothing untracked, and no error when nothing matches (`repo.glob`, #648).
pub fn list_tracked(base_dir: &Path, pattern: &str) -> Result<Option<Vec<PathBuf>>> {
    let Some(mut files) = tracked_files(base_dir, pattern, &globs(pattern)?, false)? else {
        return Ok(None);
    };
    files.sort();
    files.dedup();
    Ok(Some(files))
}

/// What a pattern lists for hashing: its files (and submodules), and the links to directories
/// whose text counts with them ([`through_links::Through::links`], #539).
#[derive(Debug, Default)]
pub struct Listed {
    pub files: Vec<PathBuf>,
    /// Each link's `/`-separated path and its text
    pub links: Vec<(String, String)>,
}

/// What hashing `pattern` reads: [`list_files`], the files it matches through tracked links to
/// directories ([`through_links`]), and every submodule the pattern could match a path inside,
/// by its gitlink, which hashes by the commit it's pinned to ([`gitlinks`]). A pattern the user
/// wrote: its case is checked with the job's other patterns ([`CaseCheck`]).
pub fn list_inputs(base_dir: &Path, pattern: &str) -> Result<Vec<PathBuf>> {
    Ok(list_inputs_with_links(base_dir, pattern)?.files)
}

/// [`list_inputs`], with the links whose text hashing counts.
pub fn list_inputs_with_links(base_dir: &Path, pattern: &str) -> Result<Listed> {
    let reaches: Option<gitlinks::Reaches> = Some(gitlinks::reaches_inside);
    list(base_dir, pattern, reaches, reaches)
}

/// What hashing a pattern cigen adds itself reads (`**/package.json`, a module's lockfile):
/// [`list_files`], and each submodule its literal leading segments reach inside
/// ([`gitlinks`]), so a pattern that could match anywhere doesn't count every submodule's pin.
pub fn list_derived(base_dir: &Path, pattern: &str) -> Result<Vec<PathBuf>> {
    Ok(list_derived_with_links(base_dir, pattern)?.files)
}

/// [`list_derived`], with the links whose text hashing counts.
pub fn list_derived_with_links(base_dir: &Path, pattern: &str) -> Result<Listed> {
    let reaches: Option<gitlinks::Reaches> = Some(gitlinks::reaches_literally);
    list(base_dir, pattern, reaches, reaches)
}

/// `pins` says which submodules the pattern counts by their pins, and `links` which tracked
/// links to directories it's matched through: `None` for none.
fn list(
    base_dir: &Path,
    pattern: &str,
    pins: Option<gitlinks::Reaches>,
    links: Option<gitlinks::Reaches>,
) -> Result<Listed> {
    let globs = globs(pattern)?;
    let mut texts = Vec::new();
    let mut files = match tracked_files(base_dir, pattern, &globs, false)? {
        Some(mut files) => {
            if pins.is_some() || links.is_some() {
                let entries = gitlinks::entries(base_dir)?;
                if let Some(reaches) = links {
                    let matcher = disk::matcher(pattern, &globs, false)?;
                    let through = through_links::reached(
                        base_dir, &globs, &matcher, reaches, &entries, &files,
                    )?;
                    files.extend(through.files);
                    texts = through.links;
                }
                if let Some(reaches) = pins {
                    files.extend(gitlinks::reached(&entries, &globs, reaches));
                }
            }
            files
        }
        None => {
            gitlinks::refuse_outside_git(base_dir)?;
            files_on_disk(base_dir, pattern, &globs)?
        }
    };
    files.sort();
    files.dedup();
    check_matched(pattern, &files)?;
    if files.is_empty() {
        braces::check_names(base_dir, pattern)?;
    }
    Ok(Listed {
        files,
        links: texts,
    })
}

/// Whether the root-relative, `/`-separated `path` is one `pattern` matches as an input glob
/// does (under a directory it matches included). A pattern cigen refuses matches nothing.
pub fn matches(pattern: &str, path: &str) -> bool {
    globs(pattern)
        .and_then(|globs| disk::matcher(pattern, &globs, false))
        .is_ok_and(|matcher| matcher.is_match(path))
}

/// A matcher for the `/`-separated paths `pattern` matches when case is ignored, for advice
/// about a glob whose case is wrong: what's hashed always matches case.
pub fn matcher_ignoring_case(pattern: &str) -> Result<globset::GlobSet> {
    disk::matcher(pattern, &globs(pattern)?, true)
}

/// The root-relative globs `pattern` stands for: the files it matches, and everything under
/// the directories it matches.
fn globs(pattern: &str) -> Result<[String; 2]> {
    check_pattern(pattern)?;
    // A separator at the start anchors the glob, as in gitignore; `./x` counts as one.
    let (anchored, rest) = match pattern.strip_prefix("./").or(pattern.strip_prefix('/')) {
        Some(rest) => (true, rest),
        None => (false, pattern),
    };
    let rest = rest.trim_end_matches('/');
    if rest.is_empty() {
        bail!("`{pattern}` names no files: write a path or a glob such as `src/**`");
    }
    let glob = if anchored || rest.contains('/') {
        rest.to_string()
    } else {
        format!("**/{rest}")
    };
    let under = format!("{glob}/**");
    Ok([glob, under])
}

/// `globs` as git's glob pathspecs ([`braces::expanded`]), written as [`git_glob`] writes them.
fn pathspecs(globs: &[String; 2]) -> Result<Vec<String>> {
    Ok(braces::expanded(globs)?
        .iter()
        .map(|one| git_glob(one))
        .collect())
}

/// `glob` as git reads it: each escape (`\*`, `\[`) as a one-character class (`[*]`, `[[]`),
/// and `\{`/`\}` as the plain brace, which git's globs don't treat specially. Git for Windows
/// reads `\` in a pathspec as a directory separator, so a `\` passed through would mean
/// something else there; a class means the same on every platform, as globset's escape does.
fn git_glob(glob: &str) -> String {
    let mut out = String::with_capacity(glob.len());
    let mut chars = glob.chars();
    while let Some(c) = chars.next() {
        match (c, c == '\\') {
            (_, true) => match chars.next() {
                Some(brace @ ('{' | '}')) => out.push(brace),
                Some(escaped) => {
                    out.push('[');
                    out.push(escaped);
                    out.push(']');
                }
                None => out.push('\\'),
            },
            (other, false) => out.push(other),
        }
    }
    out
}

/// `git ls-files` with glob magic (and `icase`, ignoring case), or `None` when `base_dir` isn't
/// in a git repository. A path that isn't UTF-8 is an error: it can't be hashed or matched.
fn tracked_files(
    base_dir: &Path,
    pattern: &str,
    globs: &[String; 2],
    icase: bool,
) -> Result<Option<Vec<PathBuf>>> {
    let Some(names) = tracked_names(base_dir, pattern, globs, icase)? else {
        return Ok(None);
    };
    let names = names
        .into_iter()
        .map(|name| String::from_utf8(name).map(PathBuf::from))
        .collect::<Result<_, _>>()
        .context("git ls-files printed a non-UTF-8 path")?;
    Ok(Some(names))
}

/// [`tracked_files`] as git prints them, each name's bytes, read once inside a [`Snapshot`].
fn tracked_names(
    base_dir: &Path,
    pattern: &str,
    globs: &[String; 2],
    icase: bool,
) -> Result<Option<Vec<Vec<u8>>>> {
    snapshot::names(base_dir, globs, icase, || {
        read_tracked_names(base_dir, pattern, globs, icase)
    })
}

/// [`tracked_names`], from git.
fn read_tracked_names(
    base_dir: &Path,
    pattern: &str,
    globs: &[String; 2],
    icase: bool,
) -> Result<Option<Vec<Vec<u8>>>> {
    let magic = if icase { "glob,icase" } else { "glob" };
    let output = crate::git::command(base_dir)
        .args(["ls-files", "-z", "--"])
        .args(pathspecs(globs)?.iter().map(|glob| format!(":({magic}){glob}")))
        // Untranslated, so "not a git repository" can be recognised.
        .env("LC_ALL", "C")
        .output()
        .with_context(|| format!("running git ls-files for the glob `{pattern}`"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("not a git repository") {
            return Ok(None);
        }
        bail!(
            "git ls-files failed for the glob `{pattern}`: {}",
            stderr.trim()
        );
    }
    Ok(Some(
        output
            .stdout
            .split(|byte| *byte == 0)
            .filter(|name| !name.is_empty())
            .map(<[u8]>::to_vec)
            .collect(),
    ))
}

/// `path` as git writes it: its components joined with `/`, whatever the OS's separator. A
/// path goes into a hash, a cache key or a glob match this way, so the same file hashes and
/// matches the same whether git listed it or a directory walk did (`docs\guide\b.md` on
/// Windows). A `\` inside a name on Linux or macOS is part of the name and stays.
pub fn slash(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests;

/// Whether `pattern` matches a file on disk that git doesn't track yet and doesn't ignore: one
/// about to be added (`git ls-files --others --exclude-standard`). False outside git, or when
/// git fails: the caller only words a note with it.
pub fn matches_untracked(base_dir: &Path, pattern: &str) -> bool {
    let Ok(globs) = globs(pattern) else {
        return false;
    };
    let Ok(pathspecs) = pathspecs(&globs) else {
        return false;
    };
    crate::git::command(base_dir)
        .args(["ls-files", "-z", "--others", "--exclude-standard", "--"])
        .args(pathspecs.iter().map(|glob| format!(":(glob){glob}")))
        .output()
        .is_ok_and(|output| output.status.success() && !output.stdout.is_empty())
}
