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

mod gitlinks;

use anyhow::{Context, Result, bail};
use globset::{GlobBuilder, GlobSetBuilder};
use std::path::{Path, PathBuf};

/// The files under `base_dir` that `pattern` matches, relative to `base_dir` and sorted.
pub fn list_files(base_dir: &Path, pattern: &str) -> Result<Vec<PathBuf>> {
    list(base_dir, pattern, false)
}

/// What hashing `pattern` reads: [`list_files`], and every submodule the pattern could match a
/// path inside, by its gitlink, which hashes by the commit it's pinned to ([`gitlinks`]).
pub fn list_inputs(base_dir: &Path, pattern: &str) -> Result<Vec<PathBuf>> {
    list(base_dir, pattern, true)
}

fn list(base_dir: &Path, pattern: &str, with_gitlinks: bool) -> Result<Vec<PathBuf>> {
    let globs = globs(pattern)?;
    let mut files = match tracked_files(base_dir, pattern, &globs)? {
        Some(mut files) => {
            if with_gitlinks {
                files.extend(gitlinks::reached(base_dir, &globs)?);
            }
            files
        }
        None => files_on_disk(base_dir, pattern, &globs)?,
    };
    files.sort();
    files.dedup();
    check_matched(pattern, &files)?;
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

/// `git ls-files` with glob magic, or `None` when `base_dir` isn't in a git repository.
fn tracked_files(
    base_dir: &Path,
    pattern: &str,
    globs: &[String; 2],
) -> Result<Option<Vec<PathBuf>>> {
    let output = crate::git::command(base_dir)
        .args(["ls-files", "-z", "--"])
        .args(globs.iter().map(|glob| format!(":(glob){}", git_glob(glob))))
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

/// Every file under the directory `dir` (relative to `base_dir`; empty for the root), relative
/// to `base_dir` and sorted: tracked files in a git repository, else the files on disk. Links
/// count as files and aren't followed, as in `git ls-files`.
pub fn files_under(base_dir: &Path, dir: &Path) -> Result<Vec<PathBuf>> {
    let dir_text = dir.to_string_lossy();
    let output = crate::git::command(base_dir)
        .args(["ls-files", "-z", "--"])
        .arg(if dir_text.is_empty() {
            ":(literal).".to_string()
        } else {
            format!(":(literal){dir_text}")
        })
        .env("LC_ALL", "C")
        .output()
        .with_context(|| format!("running git ls-files for `{dir_text}`"))?;
    let mut files: Vec<PathBuf> = if output.status.success() {
        String::from_utf8(output.stdout)
            .context("git ls-files printed a non-UTF-8 path")?
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .collect()
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !stderr.contains("not a git repository") {
            bail!("git ls-files failed for `{dir_text}`: {}", stderr.trim());
        }
        let mut files = Vec::new();
        for entry in walkdir::WalkDir::new(base_dir.join(dir))
            .into_iter()
            .filter_entry(|entry| entry.file_name() != ".git")
        {
            let entry = entry.with_context(|| format!("listing files under `{dir_text}`"))?;
            if entry.file_type().is_file() || entry.path_is_symlink() {
                let relative = entry
                    .path()
                    .strip_prefix(base_dir)
                    .expect("walkdir yields paths under its root");
                files.push(relative.to_path_buf());
            }
        }
        files
    };
    files.sort();
    Ok(files)
}

/// The same globs, applied to the files on disk.
fn files_on_disk(base_dir: &Path, pattern: &str, globs: &[String; 2]) -> Result<Vec<PathBuf>> {
    let mut set = GlobSetBuilder::new();
    for glob in globs {
        set.add(
            GlobBuilder::new(glob)
                .literal_separator(true)
                .backslash_escape(true)
                .build()
                .with_context(|| invalid_glob(pattern))?,
        );
    }
    let set = set.build().with_context(|| invalid_glob(pattern))?;
    let mut files = Vec::new();
    for entry in walkdir::WalkDir::new(base_dir)
        .into_iter()
        .filter_entry(|entry| entry.file_name() != ".git")
    {
        let entry = entry.with_context(|| format!("listing files under {}", base_dir.display()))?;
        // git tracks a symlink as a file of its own (it never descends into one), so a link
        // counts as a file here too, whatever it points at.
        if !entry.file_type().is_file() && !entry.path_is_symlink() {
            continue;
        }
        let relative = entry
            .path()
            .strip_prefix(base_dir)
            .expect("walkdir yields paths under its root");
        if set.is_match(slash(relative)) {
            files.push(relative.to_path_buf());
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::{check_separators, globs, slash};
    use std::path::Path;

    #[test]
    fn a_windows_separator_is_refused_and_an_escape_is_not() {
        for pattern in [
            r"docs\guide",
            r"docs\**",
            r"docs/guide\b.md",
            r"src\",
            r"docs\\guide",
            r"docs/guide\\",
        ] {
            let error = check_separators(pattern).unwrap_err().to_string();
            assert!(
                error.contains("separate directories with `/`"),
                "{pattern}: {error}"
            );
            assert!(globs(pattern).is_err(), "{pattern}");
        }
        assert!(
            check_separators(r"docs\guide")
                .unwrap_err()
                .to_string()
                .contains("(`docs/guide`)")
        );
        for pattern in [r"a\*.md", r"a\?", r"\[x\]", r"\{a\}", "docs/**"] {
            check_separators(pattern).unwrap_or_else(|error| panic!("{pattern}: {error}"));
        }
    }

    #[test]
    fn escapes_reach_git_as_classes() {
        assert_eq!(super::git_glob(r"docs/\[x\].md"), "docs/[[]x[]].md");
        assert_eq!(super::git_glob(r"a\*b\?"), "a[*]b[?]");
        assert_eq!(super::git_glob(r"\{a\}"), "{a}");
        assert_eq!(super::git_glob("docs/**"), "docs/**");
    }

    #[test]
    fn slash_joins_components_with_slashes() {
        assert_eq!(slash(Path::new("docs/guide/b.md")), "docs/guide/b.md");
        assert_eq!(slash(Path::new("README.md")), "README.md");
        // On Linux and macOS a backslash is part of a name.
        #[cfg(unix)]
        assert_eq!(slash(Path::new("odd\\name/b.md")), "odd\\name/b.md");
        #[cfg(windows)]
        assert_eq!(slash(Path::new("docs\\guide\\b.md")), "docs/guide/b.md");
    }

    #[test]
    fn globs_follow_gitignore() {
        let cases = [
            ("*.md", "**/*.md"),
            ("/*.md", "*.md"),
            ("./*.md", "*.md"),
            ("docs/*.md", "docs/*.md"),
            ("/docs/", "docs"),
            ("docs/", "**/docs"),
            ("Cargo.lock", "**/Cargo.lock"),
            ("src/**", "src/**"),
        ];
        for (pattern, expected) in cases {
            let [glob, under] = globs(pattern).unwrap();
            assert_eq!(glob, expected, "{pattern}");
            assert_eq!(under, format!("{expected}/**"), "{pattern}");
        }
        assert!(globs("/").is_err());
    }
}
