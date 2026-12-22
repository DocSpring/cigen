//! `cigen generate`: writes the files the providers render from the config, and removes the
//! files cigen owns but no longer writes. `--check` compares instead of writing (`check.rs`).

mod check;
mod owner;
mod render;

use super::report::{OutputFormat, print_json};
use anyhow::{Context, Result};
use render::{Rendered, render};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// What `--format json` prints when generation succeeds.
#[derive(Serialize)]
struct Generated {
    files: Vec<PathBuf>,
    removed: Vec<PathBuf>,
    warnings: Vec<cigen::report::Warning>,
}

/// The options `cigen generate` takes.
pub struct GenerateArgs {
    pub config: Option<String>,
    pub output: Option<String>,
    pub base_dir: Option<String>,
    pub format: OutputFormat,
    pub check: bool,
    /// With `check`: leave out the warnings and the check of each step cigen refuses, which
    /// never change the generated files (#950).
    pub fast: bool,
}

/// Generates CI configs from the config, or with `check`, says whether the files on disk are
/// what it would write. As JSON, prints the files written (or the stale ones) and the warnings
/// instead of progress lines. `Ok(false)` means the check found stale files and said so.
pub fn generate_command(args: GenerateArgs) -> Result<bool> {
    let json = args.format == OutputFormat::Json;
    if json {
        cigen::report::collect_warnings();
    }
    if args.fast {
        cigen::report::skip_warnings();
    }
    let say = |line: String| {
        if !json && !args.check {
            println!("{line}");
        }
    };
    // One listing of the tree for every path question while rendering (#626): the tree doesn't
    // change until the files are written.
    let rendered = {
        let _snapshot = cigen::pathspec::Snapshot::begin();
        render(
            args.config.as_deref(),
            args.output.as_deref(),
            args.base_dir.as_deref(),
            &say,
            args.fast,
        )?
    };
    if args.check {
        let fresh = check::run(&rendered, &args, json)?;
        return Ok(fresh);
    }
    let (written, removed) = write(&rendered, &say)?;
    rendered.warn();
    say("\n✨ Done!".to_string());
    if json {
        print_json(&Generated {
            files: written,
            removed,
            warnings: cigen::report::take_warnings(),
        })?;
    }
    Ok(true)
}

/// `cigen generate --config <config> --base-dir <base_dir> -o <output>` without its progress
/// lines or warnings, for `cigen replay`, which generates each commit's config this way.
pub(crate) fn generate_quietly(config: &Path, base_dir: &Path, output: &Path) -> Result<()> {
    let text = |path: &Path| path.display().to_string();
    let rendered = {
        let _snapshot = cigen::pathspec::Snapshot::begin();
        render(
            Some(&text(config)),
            Some(&text(output)),
            Some(&text(base_dir)),
            &|_| {},
            false,
        )?
    };
    write(&rendered, &|_| {})?;
    Ok(())
}

/// Writes every rendered file, then removes the files cigen owns that it no longer writes.
fn write(rendered: &Rendered, say: &dyn Fn(String)) -> Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    say(format!("\nGenerated {} file(s):", rendered.files.len()));
    let mut written = Vec::new();
    for file in &rendered.files {
        if let Some(parent) = file.full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&file.full, &file.content)
            .with_context(|| format!("Failed to write file: {}", file.full.display()))?;
        say(format!("  ✓ {}", file.shown));
        written.push(file.full.clone());
    }
    let mut removed = Vec::new();
    for orphan in &rendered.orphans {
        cigen::generated::remove(&rendered.output_dir, orphan)?;
        say(format!("  ✗ {orphan} (removed: cigen no longer writes it)"));
        removed.push(if rendered.output_dir.as_os_str() == "." {
            PathBuf::from(orphan)
        } else {
            rendered.output_dir.join(orphan)
        });
    }
    Ok((written, removed))
}

/// The project a config belongs to: the directory holding `cigen.yml` or `.cigen/`.
pub(super) fn project_root(config_path: &Path) -> PathBuf {
    match config_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

#[cfg(test)]
mod tests {
    use super::project_root;
    use std::path::{Path, PathBuf};

    #[test]
    fn the_project_root_holds_the_config() {
        assert_eq!(project_root(Path::new("/repo/.cigen")), Path::new("/repo"));
        assert_eq!(
            project_root(Path::new("/repo/cigen.yml")),
            Path::new("/repo")
        );
        assert_eq!(project_root(Path::new(".cigen")), PathBuf::from("."));
        assert_eq!(project_root(Path::new("cigen.yml")), PathBuf::from("."));
    }
}
