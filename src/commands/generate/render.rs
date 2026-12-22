//! Renders the config into the files `cigen generate` would write, without writing anything.

use super::super::project::{
    CONFIG_OUTSIDE, hash_config, locate, project_from_output, regenerate_flags,
};
use anyhow::Result;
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
    /// GitHub matrices on more than one OS, which the planner can't skip entry by entry.
    matrix_warnings: Vec<String>,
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
        for warning in &self.matrix_warnings {
            cigen::report::warn(
                cigen::planning::warnings::MIXED_OS_CODE,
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
    fast: bool,
) -> Result<Rendered> {
    let located = locate(config.map(Path::new), base_dir.map(Path::new))?;
    let (config_path, root) = (located.config.clone(), located.root.clone());
    say(format!("Loading config from: {}", located.shown.display()));
    let mut config = match fast {
        true => cigen::config::load_for_fast_check(&config_path, &root)?,
        false => cigen::config::load_for(&config_path, &root)?,
    };
    say(format!("Parsed config with {} job(s)", config.jobs.len()));
    // Each job's definition digest, from the config as `cigen hash` loads it, before anything
    // below changes it: the planner and the job compare it with their own (#671).
    let digests = cigen::timings::time("render.definition_digests", || {
        cigen::hashing::definition::definition_digests(&config)
    })?;
    for (id, digest) in digests {
        config
            .jobs
            .get_mut(&id)
            .expect("a job of the config")
            .definition_digest = Some(digest);
    }
    // Each placed form's (#863), as `cigen hash --placement` reads it.
    let placed: Vec<(String, String)> = (config.jobs.iter())
        .flat_map(|(id, job)| (job.placements.keys()).map(move |name| (id.clone(), name.clone())))
        .collect();
    for (id, placement) in placed {
        let mut placed_config = config.clone();
        cigen::config::placements::place(&mut placed_config, &id, &placement)?;
        let digest = cigen::hashing::definition::definition_digest(&placed_config, &id)?;
        (config.jobs.get_mut(&id).expect("a job of the config"))
            .placement_digests
            .insert(placement, digest);
    }
    // Each step set aside (`strict_inputs: false`) and each `trust_inputs` that covers nothing.
    for (code, warning) in &config.input_warnings {
        cigen::report::warn(code, warning.clone(), format!("warning: {warning}"));
    }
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
    for (code, warning) in cigen::config::after_all::warnings(&config)
        .into_iter()
        .chain(cigen::config::built_images::warnings(&config))
    {
        cigen::report::warn(code, warning.clone(), format!("warning: {warning}"));
    }
    for warning in &config.unused_templates {
        cigen::report::warn(
            cigen::config::templates::UNUSED_WARNING_CODE,
            warning.clone(),
            format!("warning: {warning}"),
        );
    }
    // A glob that matches nothing yet (#519): only noted, since it may be meant for files added
    // later. `validate` lists the misspellings too.
    for note in cigen::config::unmatched_inputs::check(&config, &root).notes {
        cigen::report::warn(
            cigen::config::unmatched_inputs::GLOB_CODE,
            note.clone(),
            format!("warning: {note}"),
        );
    }
    // An upload-artifact commit cigen doesn't list (a newer release): only noted, since updating
    // cigen fixes it.
    for note in cigen::inputs::unlisted_releases(&config) {
        cigen::report::warn(
            cigen::inputs::UNLISTED_RELEASE_CODE,
            note.clone(),
            format!("warning: {note}"),
        );
    }
    for warning in config.circleci_runs_on_warnings() {
        cigen::report::warn(
            CIRCLECI_RUNS_ON,
            warning.clone(),
            format!("warning: {warning}"),
        );
    }

    let plugin_dir = cigen::plugin::dir();
    say(format!("Using plugin directory: {}", plugin_dir.display()));
    let mut orchestrator = cigen::orchestrator::WorkflowOrchestrator::new(plugin_dir);
    say("Executing workflow...".to_string());
    let runtime = tokio::runtime::Runtime::new()?;
    // The generated `cigen hash` steps run in CI's checkout of the project and name the config
    // by its path from there.
    let hash = cigen::timings::time("render.hash_config", || hash_config(&located))?;
    if let Some(warning) = &hash.warning {
        cigen::report::warn(
            CONFIG_OUTSIDE,
            warning.clone(),
            format!("warning: {warning}"),
        );
    }
    let config_file = hash.file;
    let config_file = config_file.as_str();
    // Without --output, files go in the project the config belongs to, wherever cigen runs.
    let output_dir = output.map_or_else(|| root.clone(), PathBuf::from);
    // CI runs the generated steps from the output directory, its checkout's root, so they name
    // the project by its path from there (#439).
    super::super::project::output::check(&root, &output_dir)?;
    let base_dir = project_from_output(&root, &output_dir);
    // An error found on the expanded config names the file its key is in, as loading's do.
    let result = cigen::timings::time("render.providers", || {
        runtime
            .block_on(orchestrator.execute(config.clone(), config_file, &root, &base_dir))
            .map_err(
                |error| match error.downcast::<cigen::config::ConfigErrors>() {
                    Ok(errors) => cigen::config::located(&config_path, errors).into(),
                    Err(error) => error,
                },
            )
    })?;
    let planned_warnings = cigen::timings::time("render.nothing_planned", || {
        cigen::planning::warnings::nothing_planned(&config, config_file, &root)
    })?;
    let matrix_warnings = cigen::timings::time("render.mixed_os", || {
        cigen::planning::warnings::mixed_os_matrices(&config, config_file, &root)
    })?;

    // Each workflow and CircleCI config names the config it came from, by its path from the
    // output directory, so configs that share one each own only their own files.
    let source = cigen::generated::source(&config_path, &output_dir)?;
    let regenerate = regenerate_flags(config_file, &base_dir)?;
    let stamped: Vec<(String, String)> = result
        .files
        .iter()
        .map(|(path, content)| {
            let relative = relative_to_output(path, &output_dir)
                .to_string_lossy()
                .replace('\\', "/");
            let content = cigen::generated::stamp(&relative, content, &source, &regenerate);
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
    if let Some(claimed) = cigen::generated::claimed(&output_dir, &source, &relative)? {
        return Err(super::owner::refusal(&claimed, &source).into());
    }
    let orphans = cigen::generated::orphans(&output_dir, &source, &relative)?;
    Ok(Rendered {
        output_dir,
        files,
        orphans: orphans.paths,
        symlinks: orphans.symlinks,
        planned_warnings,
        matrix_warnings,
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
