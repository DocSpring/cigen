//! `cigen generate --check`: compares what `cigen generate` would write with the files on disk,
//! without writing anything. Stale means a generated file that differs or is missing, or a file
//! cigen owns that it no longer writes (`cigen::generated::owned`). Prints a unified diff for
//! each changed file and the command that fixes them all, and fails.

use super::GenerateArgs;
use super::render::Rendered;
use crate::commands::report::print_json;
use anyhow::{Context, Result};
use serde::Serialize;

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    /// On disk, but not what cigen would write.
    Changed,
    /// cigen would write it, and it isn't there.
    Missing,
    /// cigen owns it and no longer writes it.
    Orphan,
}

#[derive(Serialize, Debug)]
pub(super) struct Stale {
    pub path: String,
    pub kind: Kind,
    /// For a changed file, the unified diff from the file on disk to what cigen would write.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
}

/// What `--check --format json` prints.
#[derive(Serialize)]
struct Checked {
    fresh: bool,
    stale: Vec<Stale>,
    /// The command that brings every stale file up to date, when any is stale.
    fix: Option<String>,
    warnings: Vec<cigen::report::Warning>,
    /// What `--fast` left out, which never changes the generated files: `warnings` and
    /// `refused_steps`. Empty without it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    unchecked: Vec<&'static str>,
}

/// What `--fast` says it left out, after the result.
const FAST_NOTE: &str = "--fast left out the warnings and the check of each step cigen refuses, \
                         which never change the generated files: `cigen validate` gives both.";

/// Checks the files and reports. `Ok(true)` when every file is what cigen would write.
pub(super) fn run(rendered: &Rendered, args: &GenerateArgs, json: bool) -> Result<bool> {
    let stale = stale(rendered)?;
    rendered.warn();
    let fresh = stale.is_empty();
    let fix = (!fresh).then(|| fix_command(args));
    if json {
        print_json(&Checked {
            fresh,
            stale,
            fix,
            warnings: cigen::report::take_warnings(),
            unchecked: match args.fast {
                true => vec!["warnings", "refused_steps"],
                false => Vec::new(),
            },
        })?;
        return Ok(fresh);
    }
    let note = || {
        if args.fast {
            println!("{FAST_NOTE}");
        }
    };
    let Some(fix) = fix else {
        println!(
            "cigen generate --check: the {} generated file(s) are up to date.",
            rendered.files.len()
        );
        note();
        return Ok(true);
    };
    println!(
        "cigen generate --check: {} generated file(s) are out of date:\n",
        stale.len()
    );
    for file in &stale {
        match file.kind {
            Kind::Changed => print!("{}", file.diff.as_deref().unwrap_or_default()),
            Kind::Missing => println!(
                "missing: {} (cigen writes it, and it isn't there)",
                file.path
            ),
            Kind::Orphan => println!(
                "orphan: {} (cigen wrote it, and no longer does: `cigen generate` removes it)",
                file.path
            ),
        }
    }
    println!("\nRun `{fix}` and commit the result.");
    note();
    Ok(false)
}

/// The commit's copy of a file a sparse checkout left off the disk (skip-worktree), read from
/// git: the self-check runs in a setup job whose checkout may hold only `.cigen/` and
/// `.circleci/` (`planner: { checkout: sparse }`), and another provider's files are still the
/// commit's. `None` for any other absent file, which is missing. A file git can't read fails the
/// check.
fn left_out_by_sparse_checkout(full: &std::path::Path) -> Result<Option<Vec<u8>>> {
    let (Some(dir), Some(name)) = (full.parent(), full.file_name()) else {
        return Ok(None);
    };
    // The nearest folder on disk asks git: a sparse checkout leaves out whole folders.
    // A relative path's last folder up is "", which is the current one.
    let here = |path: &std::path::Path| match path.as_os_str().is_empty() {
        true => std::path::PathBuf::from("."),
        false => path.to_path_buf(),
    };
    let mut base = here(dir);
    let mut rel = std::path::PathBuf::from(name);
    while !base.is_dir() {
        let (Some(parent), Some(folder)) = (base.parent(), base.file_name()) else {
            return Ok(None);
        };
        rel = std::path::Path::new(folder).join(rel);
        base = here(parent);
    }
    match cigen::tree::entry(&base, &rel)? {
        cigen::tree::Entry::File {
            skip_worktree: true,
        } => cigen::tree::read(&base, &rel)
            .with_context(|| format!("Failed to read {} from git", full.display())),
        _ => Ok(None),
    }
}

/// The stale files: changed and missing ones in the order the providers rendered them, then
/// orphans, sorted.
pub(super) fn stale(rendered: &Rendered) -> Result<Vec<Stale>> {
    let mut stale = Vec::new();
    for file in &rendered.files {
        let on_disk = match std::fs::read(&file.full) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if let Some(bytes) = left_out_by_sparse_checkout(&file.full)? {
                    bytes
                } else {
                    stale.push(Stale {
                        path: file.relative.clone(),
                        kind: Kind::Missing,
                        diff: None,
                    });
                    continue;
                }
            }
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("Failed to read {}", file.full.display()));
            }
        };
        // A checkout that turns LF into CRLF (git's autocrlf on Windows) holds the same file.
        let on_disk = String::from_utf8_lossy(&on_disk).replace("\r\n", "\n");
        if on_disk != file.content {
            stale.push(Stale {
                path: file.relative.clone(),
                kind: Kind::Changed,
                diff: Some(diff(&file.relative, &on_disk, &file.content)),
            });
        }
    }
    for orphan in &rendered.orphans {
        stale.push(Stale {
            path: orphan.clone(),
            kind: Kind::Orphan,
            diff: None,
        });
    }
    Ok(stale)
}

/// The unified diff from `old` (on disk) to `new` (generated), with three lines of context.
fn diff(path: &str, old: &str, new: &str) -> String {
    similar::TextDiff::from_lines(old, new)
        .unified_diff()
        .context_radius(3)
        .header(&format!("{path} (on disk)"), &format!("{path} (generated)"))
        .to_string()
}

/// `cigen generate`, with the `--config`, `--output` and `--base-dir` this run was given.
fn fix_command(args: &GenerateArgs) -> String {
    let mut command = "cigen generate".to_string();
    if let Some(config) = &args.config {
        command.push_str(&format!(" --config {}", shell_word(config)));
    }
    if let Some(output) = &args.output {
        command.push_str(&format!(" --output {}", shell_word(output)));
    }
    if let Some(base_dir) = &args.base_dir {
        command.push_str(&format!(" --base-dir {}", shell_word(base_dir)));
    }
    command
}

/// `word` as a shell reads it back: as is when it holds only safe characters, else in single
/// quotes.
fn shell_word(word: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "._-/+=:,@".contains(c);
    if !word.is_empty() && word.chars().all(safe) {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::shell_word;

    #[test]
    fn a_path_is_quoted_only_when_the_shell_would_read_it_differently() {
        assert_eq!(shell_word(".cigen"), ".cigen");
        assert_eq!(shell_word("ci/cigen.yml"), "ci/cigen.yml");
        assert_eq!(shell_word("my dir/.cigen"), "'my dir/.cigen'");
        assert_eq!(shell_word("it's"), r"'it'\''s'");
        assert_eq!(shell_word(""), "''");
    }
}
