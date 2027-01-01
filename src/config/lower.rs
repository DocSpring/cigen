//! Checking a config document against the schema and flattening it into a `CigenConfig`.

use super::code::ErrorCode;
use super::error::{ConfigError, ConfigErrors};
use super::layout::Document;
use super::parse::{parse, parse_all};
use super::suggest;
use crate::schema::{CigenConfig, CommandDefinition, ConfigDocument, Job, WorkflowConfig};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeSet;

mod checks;
mod default_branch;
mod needs;
mod runner_labels;

use checks::{
    check_cigen_install, check_input_groups, check_pass_store, check_setup_on_fail,
    check_trust_branch_passes, check_unclaimed,
};
use needs::{merge_after, resolve_sibling_needs};

const PROVIDERS: &[&str] = &["github", "circleci"];

/// Checks the document and flattens it. Each command, workflow and job is checked on its own,
/// so one bad job doesn't hide the problems in the others; checks across jobs (`needs`, input
/// groups) run on the jobs that parsed.
pub fn lower(document: &Document) -> Result<CigenConfig, ConfigErrors> {
    // Unknown top-level keys are reported, and the rest is still checked.
    // `flags` and `templates` are read apart: each flag's problems are `invalid_flag` errors at
    // its path, and each template is merged into its jobs before they're read.
    let mut root = document.root.clone();
    let flags = root.shift_remove("flags");
    let templates = root.shift_remove("templates");
    let (top, mut errors) = parse_all(Value::Mapping(root), document, &[]);
    let flags = super::flags::parse(flags, document, &mut errors);
    let templates = super::templates::Templates::read(templates, document, &mut errors);
    let mut extended = BTreeSet::new();
    let Some(top): Option<ConfigDocument> = top else {
        return Err(ConfigErrors(errors));
    };
    let (github, runner_labels) = runner_labels::take(top.github, document, &mut errors);
    let mut config = CigenConfig {
        providers: providers(top.provider.as_ref(), document).unwrap_or_else(|error| {
            errors.push(error);
            Vec::new()
        }),
        input_groups: top.input_groups,
        unclaimed: top.unclaimed,
        default_branch: top.default_branch,
        services: top.services,
        cigen_install: top.cigen_install,
        pass_store: top.pass_store,
        planner: top.planner,
        strict_inputs: top.strict_inputs,
        runner_speedups: top.runner_speedups,
        local_clone: top.local_clone,
        act: top.act,
        placements: top.placements,
        flags,
        github,
        runner_labels,
        circleci: top.circleci,
        ..CigenConfig::default()
    };

    // Commands that failed to parse: a step may still call them, and their own error says why.
    let mut broken_commands = BTreeSet::new();
    for (name, value) in &top.commands {
        let Some(name) = name_of(name, document, &["commands"], &mut errors) else {
            continue;
        };
        match parse::<CommandDefinition>(value.clone(), document, &["commands", &name]) {
            Ok(command) => {
                config.commands.insert(name, command);
            }
            Err(found) => {
                errors.extend(found);
                broken_commands.insert(name);
            }
        }
    }

    // Jobs that failed to parse: other jobs may still name them in `needs`.
    let mut broken = BTreeSet::new();
    let mut built_by_taken = Vec::new();
    for (name, value) in &top.workflows {
        let Some(name) = name_of(name, document, &["workflows"], &mut errors) else {
            continue;
        };
        let Value::Mapping(mut settings) = value.clone() else {
            errors.push(
                document
                    .error_at(
                        ErrorCode::NotAMapping,
                        &["workflows", &name],
                        "a workflow must be a mapping",
                    )
                    .suggest("Give it `jobs:` and any workflow settings."),
            );
            continue;
        };
        let jobs = match settings.remove("jobs") {
            None | Some(Value::Null) => Mapping::new(),
            Some(Value::Mapping(jobs)) => jobs,
            Some(_) => {
                errors.push(document.error_at(
                    ErrorCode::NotAMapping,
                    &["workflows", &name, "jobs"],
                    "`jobs` must be a mapping of job ids to jobs",
                ));
                Mapping::new()
            }
        };
        match parse::<WorkflowConfig>(Value::Mapping(settings), document, &["workflows", &name]) {
            Ok(workflow) => {
                config.workflows.insert(name.clone(), workflow);
            }
            Err(found) => errors.extend(found),
        }

        let jobs_path = ["workflows", name.as_str(), "jobs"];
        for (id, value) in jobs {
            let Some(id) = name_of(&id, document, &jobs_path, &mut errors) else {
                continue;
            };
            let at = ["workflows", name.as_str(), "jobs", id.as_str()];
            if let Some(existing) = config.jobs.get(&id) {
                let other = existing.workflow.as_deref().unwrap_or_default();
                errors.push(
                    document
                        .error_at(
                            ErrorCode::DefinedTwice,
                            &at,
                            format!(
                                "job id `{id}` is used in workflow `{other}` and workflow `{name}`"
                            ),
                        )
                        .suggest("Job ids must be unique across workflows: rename one."),
                );
                continue;
            }
            let leaf = id.rsplit('/').next().unwrap_or(&id);
            if id.starts_with("cigen_") || leaf.starts_with("cigen_") {
                errors.push(
                    document
                        .error_at(ErrorCode::ReservedName, &at, format!("job id `{id}` starts with `cigen_`"))
                        .suggest(
                            "Names starting with `cigen_` are reserved for the jobs cigen adds (`cigen_gate`): rename the job.",
                        ),
                );
                broken.insert(id);
                continue;
            }
            let (value, origins) = match templates.apply(value, document, &at) {
                Ok(merged) => merged,
                Err(found) => {
                    errors.extend(found);
                    broken.insert(id);
                    continue;
                }
            };
            if let Some(error) = super::always_run::list_value(&value, document, &at) {
                errors.push(error);
                broken.insert(id);
                continue;
            }
            if let Some(error) = super::flags::empty_list(&value, document, &at) {
                errors.push(error);
            }
            let image_written = value
                .as_mapping()
                .is_some_and(|job| job.contains_key("image"));
            let mut value = value;
            let mut image_credentials = None;
            match super::built_images::take(&mut value) {
                Some(Ok(taken)) => {
                    if let Some(built_by) = taken.built_by {
                        built_by_taken.push((id.clone(), Ok(built_by)));
                    }
                    image_credentials = taken.credentials;
                }
                Some(Err(why)) => built_by_taken.push((id.clone(), Err(why))),
                None => {}
            }
            let finished = match super::finished::take(&mut value) {
                Ok(finished) => finished,
                Err((key, message, fix)) => {
                    let mut path = at.to_vec();
                    path.push(key);
                    errors.push(
                        document
                            .error_at(ErrorCode::InvalidFinishedWait, &path, &message)
                            .suggest(&fix),
                    );
                    broken.insert(id);
                    continue;
                }
            };
            let skip_false = super::skip_false::take(&mut value);
            match parse::<Job>(value, document, &at) {
                Ok(mut job) => {
                    job.skip_false = skip_false;
                    // It never gates: no `after_all` job waits for it (`gates: true` is refused).
                    job.after_finished = finished;
                    if finished && job.gates.is_none() {
                        job.gates = Some(false);
                    }
                    extended.extend(job.extends.iter().cloned());
                    // A list the job didn't write: its last template's, else its workflow's.
                    job.toolchains_from = (origins.iter().rev())
                        .find(|origin| origin.key == "toolchains")
                        .map(|origin| origin.from.clone())
                        .filter(|from| from != "the job");
                    if job.toolchains.is_empty()
                        && let Some(listed) = (config.workflows.get(&name))
                            .and_then(|workflow| workflow.toolchains.clone())
                    {
                        job.toolchains = listed;
                        job.toolchains_from = Some(format!("workflow {name}"));
                    }
                    job.template_origins = origins;
                    job.workflow = Some(name.clone());
                    job.image_written = image_written;
                    job.image_credentials = image_credentials;
                    job.stage = Some(match id.split_once('/') {
                        Some((stage, _)) => stage.to_string(),
                        None => "default".to_string(),
                    });
                    config.jobs.insert(id, job);
                }
                Err(found) => {
                    errors.extend(found);
                    broken.insert(id);
                }
            }
        }
    }

    // Before anything reads a job's `working_directory`, so input placement and the generated
    // job see the same directory.
    if config
        .providers
        .iter()
        .any(|provider| provider == "circleci")
    {
        errors.extend(super::working_directory::resolve(&mut config));
    }
    // Before commands are inlined: a call to one can't hold a `trust_inputs`.
    errors.extend(super::trust_inputs::check(&config));
    // Before commands are inlined, so the steps are as written and every command is still there.
    errors.extend(super::command_calls::check(&config, &broken_commands));
    // Before commands are inlined, which renders their sections.
    errors.extend(super::command_sections::check(&config));
    // Before the jobs are checked, so their modules are placed with the command's steps in.
    errors.extend(super::inline_commands::inline(&mut config));
    resolve_sibling_needs(&mut config.jobs, &broken);
    // Before `after_all`, which then sees each build job as a need of the jobs that run in its
    // image.
    errors.extend(super::built_images::resolve(&mut config, &built_by_taken));
    errors.extend(super::built_images::check_credentials(&config));
    // Before the checks, which then see the jobs it adds as if written in `after`.
    super::after_all::resolve(&mut config.jobs);
    errors.extend(check_input_groups(&config));
    errors.extend(check_unclaimed(&config));
    errors.extend(check_trust_branch_passes(&config));
    errors.extend(default_branch::check_default_branch(&config));
    errors.extend(check_setup_on_fail(&config));
    errors.extend(super::skip_mode::check(&config));
    errors.extend(super::skip_false::check(&config));
    errors.extend(super::always_run::check(&config));
    errors.extend(super::label_env::check(&config));
    errors.extend(super::command_inputs::check(&config));
    errors.extend(super::artifacts::check(&config));
    errors.extend(super::artifacts_overlap::check(&config));
    errors.extend(super::when_skipped::check(&config));
    errors.extend(super::narrow::check(&config));
    errors.extend(super::planner_runner::check(&config));
    errors.extend(super::workflow_runner::check(&config));
    errors.extend(super::runner_speedups::check(&config));
    errors.extend(super::local_clone::check(&config));
    errors.extend(super::triggers::check(&config));
    errors.extend(super::pipeline_contexts::lower(&mut config));
    errors.extend(super::job_triggers::check(&config));
    errors.extend(super::changed_from_main::check(&config));
    errors.extend(super::finished::check(&config));
    errors.extend(super::placements::check(&config));
    errors.extend(super::github_keys::check(&config));
    errors.extend(super::flags::check(&config));
    errors.extend(config.validate(&broken));
    errors.extend(check_cigen_install(&config, &broken));
    errors.extend(check_pass_store(&config, document));
    config.unused_templates = super::templates::unused(&templates, &extended);
    merge_after(&mut config.jobs);
    let errors: Vec<ConfigError> = errors
        .into_iter()
        .map(|error| locate(error, document))
        .collect();
    if errors.is_empty() {
        super::triggers::lower(&mut config);
        Ok(config)
    } else {
        Err(ConfigErrors(errors))
    }
}

/// Fills in the file an error is in from its key path, when the error didn't say.
pub(super) fn locate(error: ConfigError, document: &Document) -> ConfigError {
    if error.file.is_some() {
        return error;
    }
    let path: Vec<&str> = error.path.iter().map(String::as_str).collect();
    let file = document.source(&path).to_path_buf();
    let line = document.line(&path);
    let error = error.in_file(&file);
    match line {
        Some(line) if error.line.is_none() => error.on_line(line),
        _ => error,
    }
}

fn name_of(
    key: &Value,
    document: &Document,
    parent: &[&str],
    errors: &mut Vec<ConfigError>,
) -> Option<String> {
    let name = key.as_str().map(str::to_string);
    if name.is_none() {
        errors.push(
            document
                .error_at(
                    ErrorCode::NonStringKey,
                    parent,
                    format!("names must be strings, found {key:?}"),
                )
                .suggest("Quote the name."),
        );
    }
    name
}

fn providers(value: Option<&Value>, document: &Document) -> Result<Vec<String>, ConfigError> {
    let list_error = || {
        document
            .error_at(
                ErrorCode::InvalidValue,
                &["provider"],
                "`provider` must be a name or a list of names",
            )
            .suggest(format!(
                "Write `provider: github` (cigen supports: {}).",
                PROVIDERS.join(", ")
            ))
    };
    let names: Vec<String> = match value {
        None => {
            return Err(document
                .error_at(
                    ErrorCode::NoProvider,
                    &[] as &[&str],
                    "no CI provider configured",
                )
                .suggest("Add `provider: github` or `provider: circleci`."));
        }
        Some(Value::String(name)) => vec![name.clone()],
        Some(Value::Sequence(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_string))
            .collect::<Option<_>>()
            .ok_or_else(list_error)?,
        Some(_) => return Err(list_error()),
    };
    for name in &names {
        if !PROVIDERS.contains(&name.as_str()) {
            let suggestion = match suggest::closest(name, PROVIDERS) {
                Some(close) => format!("Use `{close}`."),
                None => format!("cigen supports: {}.", PROVIDERS.join(", ")),
            };
            return Err(document
                .error_at(
                    ErrorCode::UnknownProvider,
                    &["provider"],
                    format!("unknown provider `{name}`"),
                )
                .suggest(suggestion));
        }
    }
    Ok(names)
}
