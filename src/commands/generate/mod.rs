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
}

/// Generates CI configs from the config, or with `check`, says whether the files on disk are
/// what it would write. As JSON, prints the files written (or the stale ones) and the warnings
/// instead of progress lines. `Ok(false)` means the check found stale files and said so.
pub fn generate_command(args: GenerateArgs) -> Result<bool> {
    let json = args.format == OutputFormat::Json;
    if json {
        cigen::report::collect_warnings();
    }
    let say = |line: String| {
        if !json && !args.check {
            println!("{line}");
        }
    };
    let rendered = render(
        args.config.as_deref(),
        args.output.as_deref(),
        args.base_dir.as_deref(),
        &say,
    )?;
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

/// Where the provider plugins are: `CIGEN_PLUGIN_DIR`, else beside the running `cigen` (where
/// install.sh and the release archives put them, and where cargo builds them), else the system
/// plugin directory. Nothing depends on where cigen was compiled.
fn determine_plugin_dir() -> PathBuf {
    plugin_dir(
        std::env::var_os("CIGEN_PLUGIN_DIR"),
        std::env::current_exe().ok(),
        Path::new(SYSTEM_PLUGIN_DIR),
    )
}

const SYSTEM_PLUGIN_DIR: &str = "/usr/local/lib/cigen/plugins";

fn plugin_dir(
    configured: Option<std::ffi::OsString>,
    exe: Option<PathBuf>,
    system: &Path,
) -> PathBuf {
    if let Some(dir) = configured.filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    let beside_exe = exe.and_then(|exe| exe.parent().map(Path::to_path_buf));
    let has_providers = |dir: &Path| {
        ["github", "circleci"]
            .iter()
            .any(|provider| dir.join(cigen::plugin::provider_binary(provider)).is_file())
    };
    match beside_exe {
        Some(dir) if has_providers(&dir) => dir,
        _ if system.is_dir() => system.to_path_buf(),
        Some(dir) => dir,
        None => PathBuf::from("."),
    }
}

#[cfg(test)]
mod tests {
    use super::{plugin_dir, project_root};
    use std::path::{Path, PathBuf};

    #[test]
    fn plugins_are_found_beside_cigen_before_the_system_directory() {
        let bin = tempfile::tempdir().unwrap();
        let system = tempfile::tempdir().unwrap();
        let exe = Some(bin.path().join("cigen"));

        // No providers beside cigen: the system directory, when it exists.
        assert_eq!(plugin_dir(None, exe.clone(), system.path()), system.path());
        let missing = system.path().join("missing");
        assert_eq!(plugin_dir(None, exe.clone(), &missing), bin.path());

        std::fs::write(
            bin.path().join(cigen::plugin::provider_binary("github")),
            "",
        )
        .unwrap();
        assert_eq!(plugin_dir(None, exe.clone(), system.path()), bin.path());

        // CIGEN_PLUGIN_DIR wins; an empty value is ignored.
        let configured = Some("/opt/plugins".into());
        assert_eq!(
            plugin_dir(configured, exe.clone(), system.path()),
            Path::new("/opt/plugins")
        );
        assert_eq!(plugin_dir(Some("".into()), exe, system.path()), bin.path());
    }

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
