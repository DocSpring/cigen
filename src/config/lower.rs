//! Checking a config document against the schema and flattening it into a `CigenConfig`.

use super::layout::Document;
use super::suggest;
use crate::schema::{CigenConfig, CommandDefinition, Job, WorkflowConfig};
use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

const PROVIDERS: &[&str] = &["github", "circleci"];

/// The top level of a config. Commands and workflows are checked one by one afterwards, so
/// their errors can name the file they came from.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TopLevel {
    #[serde(rename = "$schema", default)]
    _schema: Option<String>,
    #[serde(default)]
    provider: Option<Value>,
    #[serde(default)]
    input_groups: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    services: Mapping,
    #[serde(default)]
    commands: Mapping,
    #[serde(default)]
    workflows: Mapping,
    #[serde(default)]
    github: Option<Mapping>,
    #[serde(default)]
    circleci: Option<Mapping>,
}

pub fn lower(document: &Document) -> Result<CigenConfig> {
    let top: TopLevel = parse(Value::Mapping(document.root.clone()), |key| {
        document.describe(&key_path(&[], key))
    })?;
    let mut config = CigenConfig {
        providers: providers(top.provider.as_ref(), document)?,
        input_groups: top.input_groups,
        services: top.services,
        github: top.github,
        circleci: top.circleci,
        ..CigenConfig::default()
    };

    for (name, value) in &top.commands {
        let name = name_of(name)?;
        let command: CommandDefinition = parse(value.clone(), |key| {
            document.describe(&key_path(&["commands", &name], key))
        })?;
        config.commands.insert(name, command);
    }

    for (name, value) in &top.workflows {
        let name = name_of(name)?;
        let Value::Mapping(mut settings) = value.clone() else {
            bail!(
                "{} must be a mapping",
                document.describe(&["workflows", &name])
            );
        };
        let jobs = match settings.remove("jobs") {
            None | Some(Value::Null) => Mapping::new(),
            Some(Value::Mapping(jobs)) => jobs,
            Some(_) => bail!(
                "{} must be a mapping of job ids to jobs",
                document.describe(&["workflows", &name, "jobs"])
            ),
        };
        let workflow: WorkflowConfig = parse(Value::Mapping(settings), |key| {
            document.describe(&key_path(&["workflows", &name], key))
        })?;
        config.workflows.insert(name.clone(), workflow);

        for (id, value) in jobs {
            let id = name_of(&id)?;
            let at = ["workflows", name.as_str(), "jobs", id.as_str()];
            let mut job: Job = parse(value, |key| document.describe(&key_path(&at, key)))?;
            job.workflow = Some(name.clone());
            job.stage = Some(match id.split_once('/') {
                Some((stage, _)) => stage.to_string(),
                None => "default".to_string(),
            });
            if let Some(existing) = config.jobs.get(&id) {
                bail!(
                    "Job id `{id}` is used in workflow `{}` and workflow `{name}`. Job ids must be unique \
                     across workflows; rename one ({}).",
                    existing.workflow.as_deref().unwrap_or_default(),
                    document.describe(&at)
                );
            }
            config.jobs.insert(id, job);
        }
    }

    resolve_sibling_needs(&mut config.jobs);
    check_input_groups(&config)?;
    config.validate()?;
    Ok(config)
}

/// Deserializes `value`, turning unknown-key errors into advice and naming where it was.
fn parse<T: DeserializeOwned>(
    value: Value,
    describe: impl Fn(Option<&str>) -> String,
) -> Result<T> {
    serde_yaml::from_value(value).map_err(|error| {
        let message = error.to_string();
        let key = message
            .split("unknown field `")
            .nth(1)
            .and_then(|rest| rest.split('`').next());
        anyhow!("{}: {}", describe(key), suggest::explain(&message))
    })
}

fn key_path<'a>(base: &[&'a str], key: Option<&'a str>) -> Vec<&'a str> {
    let mut path = base.to_vec();
    path.extend(key);
    path
}

fn name_of(key: &Value) -> Result<String> {
    key.as_str()
        .map(str::to_string)
        .with_context(|| format!("names must be strings, found {key:?}"))
}

fn providers(value: Option<&Value>, document: &Document) -> Result<Vec<String>> {
    let names: Vec<String> = match value {
        None => bail!(
            "{}: no CI provider configured. Add `provider: github` or `provider: circleci`.",
            document.source(&[]).display()
        ),
        Some(Value::String(name)) => vec![name.clone()],
        Some(Value::Sequence(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_string))
            .collect::<Option<_>>()
            .context("`provider` must be a name or a list of names")?,
        Some(_) => bail!("`provider` must be a name or a list of names"),
    };
    for name in &names {
        if !PROVIDERS.contains(&name.as_str()) {
            let hint = if name == "github-actions" {
                " Use `github`."
            } else {
                ""
            };
            bail!(
                "{}: unknown provider `{name}` (cigen supports: {}).{hint}",
                document.describe(&["provider"]),
                PROVIDERS.join(", ")
            );
        }
    }
    Ok(names)
}

/// A job in a nested directory can name a sibling without its directory: `needs: [compile]`
/// in `build/test` means `build/compile` when that exists.
fn resolve_sibling_needs(jobs: &mut BTreeMap<String, Job>) {
    let ids: Vec<String> = jobs.keys().cloned().collect();
    for (id, job) in jobs.iter_mut() {
        let Some((dir, _)) = id.rsplit_once('/') else {
            continue;
        };
        for need in &mut job.needs {
            let sibling = format!("{dir}/{need}");
            if !ids.contains(need) && ids.contains(&sibling) {
                *need = sibling;
            }
        }
    }
}

fn check_input_groups(config: &CigenConfig) -> Result<()> {
    for name in config.input_groups.keys() {
        config.input_group_patterns(name)?;
    }
    for (id, job) in &config.jobs {
        for group in job
            .inputs
            .iter()
            .filter_map(|entry| entry.strip_prefix('@'))
        {
            config
                .input_group_patterns(group)
                .with_context(|| format!("Job `{id}` uses `@{group}`"))?;
        }
    }
    Ok(())
}
