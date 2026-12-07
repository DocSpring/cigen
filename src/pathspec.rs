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
//! Outside one, the same rules are applied to the files on disk. Matching too little is a false
//! skip, so both paths are tested against each other (`tests/glob_inputs.rs`).

mod case;
mod disk;
mod gitlinks;

pub use case::CaseCheck;
pub use disk::files_under;
pub use gitlinks::{pins as submodule_pins, unchecked_submodule};

use disk::files_on_disk;

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// The files under `base_dir` that `pattern` matches, relative to `base_dir` and sorted.
pub fn list_files(base_dir: &Path, pattern: &str) -> Result<Vec<PathBuf>> {
    list(base_dir, pattern, None, false)
}

/// What hashing `pattern` reads: [`list_files`], and every submodule the pattern could match a
/// path inside, by its gitlink, which hashes by the commit it's pinned to ([`gitlinks`]). A
/// pattern the user wrote, so one that matches nothing but matches a file in another case is
/// refused ([`case`]).
pub fn list_inputs(base_dir: &Path, pattern: &str) -> Result<Vec<PathBuf>> {
    list(base_dir, pattern, Some(gitlinks::reaches_inside), true)
}

/// What hashing a pattern cigen adds itself reads (`**/package.json`, a module's lockfile):
/// [`list_files`], and each submodule its literal leading segments reach inside
/// ([`gitlinks`]), so a pattern that could match anywhere doesn't count every submodule's pin.
pub fn list_derived(base_dir: &Path, pattern: &str) -> Result<Vec<PathBuf>> {
    list(base_dir, pattern, Some(gitlinks::reaches_literally), false)
}

/// `reaches` says which submodules the pattern counts by their pins: `None` for none. `case`
/// refuses a pattern that matches nothing but matches a file in another case.
fn list(
    base_dir: &Path,
    pattern: &str,
    reaches: Option<gitlinks::Reaches>,
    case: bool,
) -> Result<Vec<PathBuf>> {
    let globs = globs(pattern)?;
    let in_git;
    let mut files = match tracked_files(base_dir, pattern, &globs, false)? {
        Some(mut files) => {
            in_git = true;
            if let Some(reaches) = reaches {
                files.extend(gitlinks::reached(base_dir, &globs, reaches)?);
            }
            files
        }
        None => {
            in_git = false;
            gitlinks::refuse_outside_git(base_dir)?;
            files_on_disk(base_dir, pattern, &globs, false)?
        }
    };
    files.sort();
    files.dedup();
    check_matched(pattern, &files)?;
    if case && files.is_empty() {
        let mut spellings = if in_git {
            tracked_files(base_dir, pattern, &globs, true)?.unwrap_or_default()
        } else {
            files_on_disk(base_dir, pattern, &globs, true)?
        };
        spellings.sort();
        case::refuse(
            pattern,
            &spellings.iter().map(|p| slash(p)).collect::<Vec<_>>(),
        )?;
    }
    Ok(files)
}

/// The error for a glob globset can't parse, with the `/` hint when it has a `\`.
fn invalid_glob(pattern: &str) -> String {
    if pattern.contains('\\') {
        format!(
            "`{pattern}` isn't a valid glob: if `\\` is a Windows separator, separate directories \
             with `/` (`{}`)",
            with_slashes(pattern)
        )
    } else {
        format!("`{pattern}` isn't a valid glob")
    }
}

/// `pattern` with each run of `\` made one `/`: the spelling an error suggests.
fn with_slashes(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len());
    for c in pattern.chars() {
        if c != '\\' {
            out.push(c);
        } else if !out.ends_with('/') {
            out.push('/');
        }
    }
    out
}

/// Refuses a pattern with a `\` that matches no files. `\*`, `\?`, `\[` and the rest are
/// escapes, but `src\*.rs` or `docs\[guide]` is far more often a Windows path than a literal
/// `*`, and as an escape it matches nothing: a false skip. A real escape names a file that
/// exists (`docs/\[x\].md`).
pub fn check_matched(pattern: &str, files: &[PathBuf]) -> Result<()> {
    if pattern.contains('\\') && files.is_empty() {
        bail!(
            "`{pattern}` has a `\\` and matches no files: it looks like a Windows path, so \
             separate directories with `/` (`{}`)",
            with_slashes(pattern)
        );
    }
    Ok(())
}

/// Refuses a `\` that doesn't escape a glob metacharacter (`\*`, `\?`, `\[`, `\]`, `\{`, `\}`).
/// In a glob `\` escapes the next character, so `docs\guide` (a Windows path) is `docsguide`
/// and silently matches nothing: a false skip. `\**` is refused too (it's `docs\**` with
/// Windows' separator), and so is `\\`, a literal `\`, which no file on Windows can have. An
/// escape that matches nothing is refused by `check_matched`.
pub fn check_separators(pattern: &str) -> Result<()> {
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            continue;
        }
        let escapes = match chars.next() {
            Some('*') => chars.peek() != Some(&'*'),
            Some('?' | '[' | ']' | '{' | '}') => true,
            _ => false,
        };
        if !escapes {
            bail!(
                "`{pattern}` has a `\\`, which escapes the next character in a glob: separate \
                 directories with `/`, on Windows too (`{}`)",
                with_slashes(pattern)
            );
        }
    }
    Ok(())
}

/// The root-relative globs `pattern` stands for: the files it matches, and everything under
/// the directories it matches.
fn globs(pattern: &str) -> Result<[String; 2]> {
    check_separators(pattern)?;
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
/// in a git repository.
fn tracked_files(
    base_dir: &Path,
    pattern: &str,
    globs: &[String; 2],
    icase: bool,
) -> Result<Option<Vec<PathBuf>>> {
    let magic = if icase { "glob,icase" } else { "glob" };
    let output = crate::git::command(base_dir)
        .args(["ls-files", "-z", "--"])
        .args(globs.iter().map(|glob| format!(":({magic}){}", git_glob(glob))))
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
    let stdout =
        String::from_utf8(output.stdout).context("git ls-files printed a non-UTF-8 path")?;
    Ok(Some(
        stdout
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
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
