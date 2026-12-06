//! Renders the config into the files `cigen generate` would write, without writing anything.

use super::{determine_plugin_dir, project_root};
use anyhow::{Context, Result};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The code of the warning about a workflow that runs untrusted code where it keeps passes
/// (`cigen::untrusted_checkout`).
const UNTRUSTED_CHECKOUT: &str = "untrusted_checkout";

/// One file the providers rendered.
pub(super) struct File {
    /// The path the provider gave, for messages.
    pub shown: String,
    /// The path relative to the output directory, `/`-separated.
    pub relative: String,
    /// Where it's written.
    pub full: PathBuf,
    pub content: String,
}

/// Everything `cigen generate` would write, and what it needs to find the files it owns.
pub(super) struct Rendered {
    /// The config's file name (`.cigen` or `cigen.yml`), which a generated file's header names.
    pub config_file: String,
    pub output_dir: PathBuf,
    pub files: Vec<File>,
    /// The warnings to give once the files are written or checked.
    planned_warnings: Vec<String>,
}

impl Rendered {
    /// The files cigen owns in the output directory that it no longer writes, relative to it.
    pub fn orphans(&self) -> Result<Vec<String>> {
        let rendered: BTreeSet<&str> = self.files.iter().map(|f| f.relative.as_str()).collect();
        Ok(
            cigen::generated::owned_files(&self.output_dir, &self.config_file)?
                .into_iter()
                .filter(|path| !rendered.contains(path.as_str()))
                .collect(),
        )
    }

    /// Gives the warnings about jobs nothing plans.
    pub fn warn(&self) {
        for warning in &self.planned_warnings {
            cigen::report::warn(
                cigen::planning::warnings::CODE,
                warning.clone(),
                format!("warning: {warning}"),
            );
        }
    }
}

/// Loads the config (`config`, else the one found here), runs the providers, and works out
/// where each file goes (`output`, else the project the config belongs to). `say` gets the
/// progress lines.
pub(super) fn render(
    config: Option<&str>,
    output: Option<&str>,
    say: &dyn Fn(String),
) -> Result<Rendered> {
    let config_path = match config {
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

    let plugin_dir = determine_plugin_dir();
    say(format!("Using plugin directory: {}", plugin_dir.display()));
    let mut orchestrator = cigen::orchestrator::WorkflowOrchestrator::new(plugin_dir);
    say("Executing workflow...".to_string());
    let runtime = tokio::runtime::Runtime::new()?;
    let config_file = config_path
        .file_name()
        .and_then(|name| name.to_str())
        .with_context(|| format!("Config path has no file name: {}", config_path.display()))?;
    let root = project_root(&config_path);
    let result = runtime.block_on(orchestrator.execute(config.clone(), config_file, &root))?;
    let planned_warnings = cigen::planning::warnings::nothing_planned(&config, config_file, &root)?;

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

    let files = result
        .files
        .iter()
        .map(|(path, content)| {
            let relative = relative_to_output(path, &output_dir);
            let full = if output_dir.as_os_str() == "." {
                relative.clone()
            } else if relative.as_os_str().is_empty() {
                output_dir.clone()
            } else {
                output_dir.join(&relative)
            };
            File {
                shown: path.clone(),
                relative: relative.to_string_lossy().replace('\\', "/"),
                full,
                content: content.clone(),
            }
        })
        .collect();
    Ok(Rendered {
        config_file: config_file.to_string(),
        output_dir,
        files,
        planned_warnings,
    })
}

/// A provider's path, without the output directory's own name in front when it has one.
fn relative_to_output(path: &str, output_dir: &Path) -> PathBuf {
    let path = PathBuf::from(path);
    if output_dir.as_os_str() == "." || !path.is_relative() {
        return path;
    }
    match output_dir.file_name() {
        Some(name) => path
            .strip_prefix(name)
            .map(Path::to_path_buf)
            .unwrap_or(path),
        None => path,
    }
}
