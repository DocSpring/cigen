use super::report::{OutputFormat, print_json};
use anyhow::{Context, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// The code of the warning about a workflow that runs untrusted code where it keeps passes
/// (`cigen::untrusted_checkout`).
const UNTRUSTED_CHECKOUT: &str = "untrusted_checkout";
const CIRCLECI_RUNS_ON: &str = "circleci_runs_on";

/// What `--format json` prints when generation succeeds.
#[derive(Serialize)]
struct Generated {
    files: Vec<PathBuf>,
    warnings: Vec<cigen::report::Warning>,
}

#[allow(clippy::collapsible_if)]
/// Generate CI configs from cigen.yml. As JSON, prints the files written and the warnings
/// instead of progress lines.
pub fn generate_command(
    file: Option<String>,
    output: Option<String>,
    format: OutputFormat,
) -> Result<()> {
    let json = format == OutputFormat::Json;
    if json {
        cigen::report::collect_warnings();
    }
    let say = |line: String| {
        if !json {
            println!("{line}");
        }
    };
    let config_path = match file {
        Some(path) => PathBuf::from(path),
        None => cigen::config::find(Path::new("."))?,
    };

    say(format!("Loading config from: {}", config_path.display()));
    let config = cigen::config::load(&config_path)?;

    say(format!("Parsed config with {} job(s)", config.jobs.len()));
    for warning in cigen::untrusted_checkout::warnings(&config) {
        cigen::report::warn(
            UNTRUSTED_CHECKOUT,
            warning.clone(),
            format!("warning: {warning}"),
        );
    }
    for warning in config.circleci_runs_on_warnings() {
        cigen::report::warn(
            CIRCLECI_RUNS_ON,
            warning.clone(),
            format!("warning: {warning}"),
        );
    }

    // Determine plugin directory (where provider binaries are)
    let plugin_dir = determine_plugin_dir();
    say(format!("Using plugin directory: {}", plugin_dir.display()));

    // Create orchestrator
    let mut orchestrator = cigen::orchestrator::WorkflowOrchestrator::new(plugin_dir);

    // Execute workflow
    say("Executing workflow...".to_string());
    let runtime = tokio::runtime::Runtime::new()?;
    let config_file = config_path
        .file_name()
        .and_then(|name| name.to_str())
        .with_context(|| format!("Config path has no file name: {}", config_path.display()))?;
    let root = project_root(&config_path);
    let result = runtime.block_on(orchestrator.execute(config.clone(), config_file, &root))?;
    let warnings = cigen::planning::warnings::nothing_planned(&config, config_file, &root)?;

    // Write output files
    // Without --output, files go in the project the config belongs to, wherever cigen runs.
    let output_dir = output
        .map(PathBuf::from)
        .unwrap_or_else(|| project_root(&config_path));

    // A workflow GitHub would refuse is never written; one near the limit is a warning.
    let size_warnings = cigen::workflow_size::check(
        result
            .files
            .iter()
            .map(|(path, content)| (path.as_str(), content.as_str())),
        &config_path,
    )?;
    for warning in size_warnings {
        cigen::report::warn(
            cigen::workflow_size::CODE,
            warning.clone(),
            format!("warning: {warning}"),
        );
    }

    say(format!("\nGenerated {} file(s):", result.files.len()));
    let mut written = Vec::new();
    for (path, content) in &result.files {
        let mut relative_path = PathBuf::from(path);

        if output_dir.as_os_str() != "." && relative_path.is_relative() {
            if let Some(output_name) = output_dir.file_name() {
                if relative_path.starts_with(output_name) {
                    if let Ok(stripped) = relative_path.strip_prefix(output_name) {
                        relative_path = stripped.to_path_buf();
                    }
                }
            }
        }

        let full_path = if output_dir.as_os_str() == "." {
            relative_path.clone()
        } else if relative_path.as_os_str().is_empty() {
            output_dir.clone()
        } else {
            output_dir.join(&relative_path)
        };

        // Create parent directories if needed
        if let Some(parent) = full_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        std::fs::write(&full_path, content)
            .with_context(|| format!("Failed to write file: {}", full_path.display()))?;

        say(format!("  ✓ {}", path));
        written.push(full_path);
    }

    for warning in &warnings {
        cigen::report::warn(
            cigen::planning::warnings::CODE,
            warning.clone(),
            format!("warning: {warning}"),
        );
    }
    say("\n✨ Done!".to_string());
    if json {
        print_json(&Generated {
            files: written,
            warnings: cigen::report::take_warnings(),
        })?;
    }
    Ok(())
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
