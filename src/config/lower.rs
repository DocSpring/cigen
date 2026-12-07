//! Checking a config document against the schema and flattening it into a `CigenConfig`.

use super::code::ErrorCode;
use super::error::{ConfigError, ConfigErrors};
use super::layout::Document;
use super::parse::{parse, parse_all};
use super::suggest;
use crate::schema::{CigenConfig, CommandDefinition, ConfigDocument, Job, WorkflowConfig};
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

mod checks;

use checks::{check_cigen_install, check_input_groups, check_pass_store, check_unclaimed};

const PROVIDERS: &[&str] = &["github", "circleci"];

/// Checks the document and flattens it. Each command, workflow and job is checked on its own,
/// so one bad job doesn't hide the problems in the others; checks across jobs (`needs`, input
/// groups) run on the jobs that parsed.
pub fn lower(document: &Document) -> Result<CigenConfig, ConfigErrors> {
    // Unknown top-level keys are reported, and the rest is still checked.
    // `flags` is parsed apart, so each flag's problems are `invalid_flag` errors at its path.
    let mut root = document.root.clone();
    let flags = root.shift_remove("flags");
    let (top, mut errors) = parse_all(Value::Mapping(root), document, &[]);
    let flags = super::flags::parse(flags, document, &mut errors);
    let Some(top): Option<ConfigDocument> = top else {
        return Err(ConfigErrors(errors));
    };
    let mut config = CigenConfig {
        providers: providers(top.provider.as_ref(), document).unwrap_or_else(|error| {
            errors.push(error);
            Vec::new()
        }),
        input_groups: top.input_groups,
        unclaimed: top.unclaimed,
        services: top.services,
        cigen_install: top.cigen_install,
        pass_store: top.pass_store,
        planner: top.planner,
        act: top.act,
        flags,
        github: top.github,
        circleci: top.circleci,
        ..CigenConfig::default()
    };

    for (name, value) in &top.commands {
        let Some(name) = name_of(name, document, &["commands"], &mut errors) else {
            continue;
        };
        match parse::<CommandDefinition>(value.clone(), document, &["commands", &name]) {
            Ok(command) => {
                config.commands.insert(name, command);
            }
            Err(found) => errors.extend(found),
        }
    }

    // Jobs that failed to parse: other jobs may still name them in `needs`.
    let mut broken = BTreeSet::new();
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
            // A list of branches is planned (DIRECTION.md): say so at the key, not serde's
            // "expected a boolean" at the job.
            if let Some(Value::Sequence(_)) =
                value.as_mapping().and_then(|job| job.get("always_run"))
            {
                let key = [at[0], at[1], at[2], at[3], "always_run"];
                errors.push(
                    document
                        .error_at(ErrorCode::InvalidValue, &key, "`always_run` takes `true` or `false`; a list of branches isn't built yet")
                        .suggest("Use `true`, which runs the job on every push to any branch."),
                );
                broken.insert(id);
                continue;
            }
            if let Some(error) = super::flags::empty_list(&value, document, &at) {
                errors.push(error);
            }
            let image_written = value
                .as_mapping()
                .is_some_and(|job| job.contains_key("image"));
            match parse::<Job>(value, document, &at) {
                Ok(mut job) => {
                    job.workflow = Some(name.clone());
                    job.image_written = image_written;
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

    resolve_sibling_needs(&mut config.jobs, &broken);
    errors.extend(check_input_groups(&config));
    errors.extend(check_unclaimed(&config));
    errors.extend(super::skip_mode::check(&config));
    errors.extend(super::always_run::check(&config));
    errors.extend(super::planner_runner::check(&config));
    errors.extend(super::workflow_runner::check(&config));
    errors.extend(super::triggers::check(&config));
    errors.extend(super::flags::check(&config));
    errors.extend(config.validate(&broken));
    errors.extend(check_cigen_install(&config, &broken));
    errors.extend(check_pass_store(&config, document));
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
fn locate(error: ConfigError, document: &Document) -> ConfigError {
    if error.file.is_some() {
        return error;
    }
    let path: Vec<&str> = error.path.iter().map(String::as_str).collect();
    let file = document.source(&path).to_path_buf();
    error.in_file(&file)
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

/// A job in a nested directory can name a sibling without its directory: `needs: [compile]`
/// in `build/test` means `build/compile` when that exists.
fn resolve_sibling_needs(jobs: &mut BTreeMap<String, Job>, broken: &BTreeSet<String>) {
    let ids: Vec<String> = jobs.keys().chain(broken).cloned().collect();
    for (id, job) in jobs.iter_mut() {
        let Some((dir, _)) = id.rsplit_once('/') else {
            continue;
        };
        for need in job.needs.iter_mut().chain(job.after.iter_mut()) {
            let sibling = format!("{dir}/{need}");
            if !ids.contains(need) && ids.contains(&sibling) {
                *need = sibling;
            }
        }
    }
}

/// Adds each job's `after` to its `needs`, once checked: an `after` job is waited for, generated
/// and hashed exactly like a need. Only the planner's closure, and the checks that the job
/// consumes nothing from it, read `after` on its own.
fn merge_after(jobs: &mut BTreeMap<String, Job>) {
    for job in jobs.values_mut() {
        for after in &job.after {
            if !job.needs.contains(after) {
                job.needs.push(after.clone());
            }
        }
    }
}
