//! Renders the config into the files `cigen generate` would write, without writing anything.

use super::super::project::{config_in_root, locate};
use super::determine_plugin_dir;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// The code of the warning about a workflow that runs untrusted code where it keeps passes
/// (`cigen::untrusted_checkout`).
const UNTRUSTED_CHECKOUT: &str = "untrusted_checkout";
/// The code of the warning about a workflow `runs_on` in a config that generates for CircleCI.
const CIRCLECI_RUNS_ON: &str = "circleci_runs_on";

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

/// Everything `cigen generate` would write, and the files it owns and no longer writes.
pub(super) struct Rendered {
    pub output_dir: PathBuf,
    pub files: Vec<File>,
    /// The files in the output directory cigen owns and doesn't write, relative to it, found
    /// before anything is written.
    pub orphans: Vec<String>,
    /// The directories cigen didn't look in for orphans because they're symlinks.
    symlinks: Vec<String>,
    /// The warnings to give once the files are written or checked.
    planned_warnings: Vec<String>,
    /// Gate checks a workflow's `triggers:` keep off pull requests.
    trigger_warnings: Vec<String>,
    /// Pull request base branches CircleCI can't filter on.
    bases_warnings: Vec<String>,
}

impl Rendered {
    /// Gives the warnings about jobs nothing plans and directories cigen didn't scan.
    pub fn warn(&self) {
        for warning in &self.planned_warnings {
            cigen::report::warn(
                cigen::planning::warnings::CODE,
                warning.clone(),
                format!("warning: {warning}"),
            );
        }
        for warning in &self.trigger_warnings {
            cigen::report::warn(
                cigen::config::triggers::WARNING_CODE,
                warning.clone(),
                format!("warning: {warning}"),
            );
        }
        for warning in &self.bases_warnings {
            cigen::report::warn(
                cigen::config::triggers::BASES_WARNING_CODE,
                warning.clone(),
                format!("warning: {warning}"),
            );
        }
        for dir in &self.symlinks {
            let message = format!(
                "{dir} is a symlink, so cigen didn't look in it for files it no longer writes, \
                 and removes none there: make it a directory to have them removed"
            );
            cigen::report::warn(
                cigen::generated::SYMLINK_CODE,
                message.clone(),
                format!("warning: {message}"),
            );
        }
    }
}

/// Loads the config (`config`, else the one found in `base_dir` or here) for its project
/// (`base_dir`, else the folder that holds it: `super::super::project`), runs the providers, and
/// works out where each file goes (`output`, else the project). `say` gets the progress lines.
pub(super) fn render(
    config: Option<&str>,
    output: Option<&str>,
    base_dir: Option<&str>,
    say: &dyn Fn(String),
) -> Result<Rendered> {
    let located = locate(config.map(Path::new), base_dir.map(Path::new))?;
    let (config_path, root) = (located.config, located.root);
    say(format!("Loading config from: {}", located.shown.display()));
    let config = cigen::config::load_for(&config_path, &root)?;
    say(format!("Parsed config with {} job(s)", config.jobs.len()));
    for warning in cigen::untrusted_checkout::warnings(&config) {
        cigen::report::warn(
            UNTRUSTED_CHECKOUT,
            warning.clone(),
            format!("warning: {warning}"),
        );
    }
    for warning in cigen::config::flags::warnings(&config) {
        cigen::report::warn(
            cigen::config::flags::WARNING_CODE,
            warning.clone(),
            format!("warning: {warning}"),
        );
    }
    for warning in &config.unused_templates {
        cigen::report::warn(
            cigen::config::templates::UNUSED_WARNING_CODE,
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

    let plugin_dir = determine_plugin_dir();
    say(format!("Using plugin directory: {}", plugin_dir.display()));
    let mut orchestrator = cigen::orchestrator::WorkflowOrchestrator::new(plugin_dir);
    say("Executing workflow...".to_string());
    let runtime = tokio::runtime::Runtime::new()?;
    // The generated `cigen hash` steps run in CI's checkout of the project and name the config
    // by its path from there.
    let config_file = match config_in_root(&config_path, &root) {
        Some(inside) => inside,
        None => {
            let name = config_path
                .file_name()
                .and_then(|name| name.to_str())
                .with_context(|| {
                    format!("Config path has no file name: {}", config_path.display())
                })?
                .to_string();
            let warning = outside_warning(&located.shown, &root, &name);
            cigen::report::warn(
                CONFIG_OUTSIDE,
                warning.clone(),
                format!("warning: {warning}"),
            );
            name
        }
    };
    let config_file = config_file.as_str();
    let result = runtime.block_on(orchestrator.execute(config.clone(), config_file, &root))?;
    let planned_warnings = cigen::planning::warnings::nothing_planned(&config, config_file, &root)?;

    // Without --output, files go in the project the config belongs to, wherever cigen runs.
    let output_dir = output.map_or_else(|| root.clone(), PathBuf::from);
    // Each workflow and CircleCI config names the config it came from, by its path from the
    // output directory, so configs that share one each own only their own files.
    let source = cigen::generated::source(&config_path, &output_dir)?;
    let config_flag = cigen::plugin::config_file::config_flag(config_file)?;
    let stamped: Vec<(String, String)> = result
        .files
        .iter()
        .map(|(path, content)| {
            let relative = relative_to_output(path, &output_dir)
                .to_string_lossy()
                .replace('\\', "/");
            let content = cigen::generated::stamp(&relative, content, &source, &config_flag);
            (path.clone(), content)
        })
        .collect();

    // A workflow GitHub would refuse is never written; one near the limit is a warning.
    let size_warnings = cigen::workflow_size::check(
        stamped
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

    let files: Vec<File> = stamped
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
    let relative: Vec<&str> = files.iter().map(|file| file.relative.as_str()).collect();
    let orphans = cigen::generated::orphans(&output_dir, &source, &relative)?;
    Ok(Rendered {
        output_dir,
        files,
        orphans: orphans.paths,
        symlinks: orphans.symlinks,
        planned_warnings,
        trigger_warnings: cigen::config::triggers::gate_warnings(&config),
        bases_warnings: cigen::config::triggers::circleci_warnings(&config),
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

/// The warning's code, stable for `--format json`.
const CONFIG_OUTSIDE: &str = "config_outside_base_dir";

/// A config outside the project it's generated for (`--base-dir`): the generated hash steps run
/// in CI's checkout, which doesn't have it.
fn outside_warning(config: &Path, root: &Path, name: &str) -> String {
    format!(
        "the config `{}` is outside the project `{}`, so the generated `cigen hash` steps, which run \
         in CI's checkout of the project, won't find it: copy it to `{}` before CI runs these \
         workflows",
        config.display(),
        root.display(),
        root.join(name).display()
    )
}
