use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

#[allow(clippy::collapsible_if)]
/// Generate CI configs from cigen.yml
pub fn generate_command(file: Option<String>, output: Option<String>) -> Result<()> {
    let config_path = match file {
        Some(path) => PathBuf::from(path),
        None => cigen::config::find(Path::new("."))?,
    };

    println!("Loading config from: {}", config_path.display());
    let config = cigen::config::load(&config_path)?;

    println!("Parsed config with {} job(s)", config.jobs.len());

    // Determine plugin directory (where provider binaries are)
    let plugin_dir = determine_plugin_dir();
    println!("Using plugin directory: {}", plugin_dir.display());

    // Create orchestrator
    let mut orchestrator = cigen::orchestrator::WorkflowOrchestrator::new(plugin_dir);

    // Execute workflow
    println!("Executing workflow...");
    let runtime = tokio::runtime::Runtime::new()?;
    let config_file = config_path
        .file_name()
        .and_then(|name| name.to_str())
        .with_context(|| format!("Config path has no file name: {}", config_path.display()))?;
    let result =
        runtime.block_on(orchestrator.execute(config, config_file, &project_root(&config_path)))?;

    // Write output files
    // Without --output, files go in the project the config belongs to, wherever cigen runs.
    let output_dir = output
        .map(PathBuf::from)
        .unwrap_or_else(|| project_root(&config_path));

    println!("\nGenerated {} file(s):", result.files.len());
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

        println!("  ✓ {}", path);
    }

    println!("\n✨ Done!");

    Ok(())
}

/// The project a config belongs to: the directory holding `cigen.yml` or `.cigen/`.
fn project_root(config_path: &Path) -> PathBuf {
    match config_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// Determine where plugin binaries are located
fn determine_plugin_dir() -> PathBuf {
    // Respect explicit plugin directory override
    if let Ok(dir) = std::env::var("CIGEN_PLUGIN_DIR")
        && !dir.trim().is_empty()
    {
        return PathBuf::from(dir);
    }

    // Default installation path for packaged binaries
    let installed_dir = PathBuf::from("/usr/local/lib/cigen/plugins");
    if installed_dir.exists() {
        return installed_dir;
    }

    // In development, use target/debug
    // In production, use the same directory as the cigen binary

    // Check if we're in development (target/debug or target/release exists)
    let cargo_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let debug_dir = cargo_dir.join("target/debug");
    let release_dir = cargo_dir.join("target/release");

    if debug_dir.exists() {
        return debug_dir;
    } else if release_dir.exists() {
        return release_dir;
    }

    // Production: same directory as binary
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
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
