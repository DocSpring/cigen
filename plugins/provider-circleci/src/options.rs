//! Top-level CircleCI options read from the raw config: setup job, checkout, orbs and services.
use crate::heredoc::read_value;
use anyhow::{Result, bail};
use serde_yaml::Value;
mod services;
pub(crate) use services::{ServiceDefinition, extract_services};

#[derive(Clone, Debug, Default)]
pub(crate) struct SetupOptions {
    pub(crate) image: Option<String>,
    pub(crate) resource_class: Option<String>,
    pub(crate) self_check: Option<SelfCheckOptions>,
    pub(crate) on_fail: Option<OnFailOptions>,
}

/// `setup_options: { on_fail: { steps, scheduled_only } }` (#1073): `run` steps the setup job
/// runs when one of its steps failed (`when: on_fail`), on every pipeline or only on scheduled
/// ones, which nobody watches as they run.
#[derive(Clone, Debug, Default)]
pub(crate) struct OnFailOptions {
    pub(crate) scheduled_only: bool,
    /// Each step's `run` mapping, with `command` and whatever else it set.
    pub(crate) steps: Vec<serde_yaml::Mapping>,
}

/// The keys of a `run` step `on_fail` takes. cigen sets `when` itself.
const ON_FAIL_RUN_KEYS: &[&str] = &[
    "name",
    "command",
    "shell",
    "environment",
    "working_directory",
    "no_output_timeout",
    "background",
];

fn extract_on_fail(value: &Value) -> Result<OnFailOptions> {
    let Value::Mapping(map) = value else {
        bail!(
            "`setup_options.on_fail` must be a mapping: `on_fail: {{ steps: [...], scheduled_only: true }}`"
        )
    };
    for key in map.keys() {
        match key.as_str() {
            Some("steps" | "scheduled_only") => {}
            _ => bail!(
                "`setup_options.on_fail` takes `steps` and `scheduled_only`, not `{}`",
                serde_yaml::to_string(key).unwrap_or_default().trim()
            ),
        }
    }
    let scheduled_only = match map.get("scheduled_only") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => bail!("`setup_options.on_fail.scheduled_only` must be `true` or `false`"),
    };
    let Some(Value::Sequence(listed)) = map.get("steps") else {
        bail!(
            "`setup_options.on_fail` needs `steps`: a list of `run` steps to run when the setup job fails"
        )
    };
    if listed.is_empty() {
        bail!(
            "`setup_options.on_fail.steps` is empty: list the `run` steps to run when the setup job fails"
        )
    }
    let mut steps = Vec::new();
    for step in listed {
        let run = step
            .as_mapping()
            .filter(|step| step.len() == 1)
            .and_then(|step| step.get("run"));
        let mut run = match run {
            Some(Value::String(command)) => {
                let mut run = serde_yaml::Mapping::new();
                run.insert("command".into(), command.clone().into());
                run
            }
            Some(Value::Mapping(run)) => run.clone(),
            _ => bail!(
                "`setup_options.on_fail.steps` takes only `run` steps, since CircleCI runs only those when a step failed (`when: on_fail`), found {}",
                serde_yaml::to_string(step).unwrap_or_default().trim()
            ),
        };
        for key in run.keys() {
            let name = key.as_str().unwrap_or_default();
            if name == "when" {
                bail!(
                    "a step in `setup_options.on_fail.steps` sets `when`: cigen runs each one `when: on_fail`, so leave it out"
                );
            }
            if !ON_FAIL_RUN_KEYS.contains(&name) {
                bail!("a `run` step in `setup_options.on_fail.steps` doesn't take `{name}`");
            }
        }
        if !run.get("command").is_some_and(Value::is_string) {
            bail!("a `run` step in `setup_options.on_fail.steps` needs a `command`");
        }
        run.insert("when".into(), "on_fail".into());
        steps.push(run);
    }
    Ok(OnFailOptions {
        scheduled_only,
        steps,
    })
}

/// The pipeline value the setup job reads to tell a scheduled pipeline apart
/// (`circleci: { scheduled_pipeline_signal: ... }`). CircleCI refuses a config naming a value its
/// pipeline doesn't define, so only one can be named: Cloud defines `pipeline.trigger.type`,
/// Server `pipeline.schedule.name`, and a project connected through GitLab neither, so `none`
/// reads no value and its scheduled pipelines skip like any other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ScheduledSignal {
    #[default]
    TriggerType,
    ScheduleName,
    None,
}

impl ScheduledSignal {
    /// Shell lines to run first, then a test that's true in a scheduled pipeline, or none when
    /// nothing tells one apart. `pipeline.trigger.type` is one of a fixed set of words, but a
    /// schedule's name is whatever its author typed, which CircleCI pastes in raw: a quote in it
    /// would break the test (and skip), and a `$(...)` would run, so it's read from a quoted
    /// heredoc into a variable first.
    pub(crate) fn test(self) -> Option<(String, &'static str)> {
        match self {
            Self::TriggerType => Some((
                String::new(),
                r#"[ "<< pipeline.trigger.type >>" = "schedule" ]"#,
            )),
            Self::ScheduleName => Some((
                read_value("cigen_schedule", "pipeline.schedule.name"),
                r#"[ -n "$cigen_schedule" ]"#,
            )),
            Self::None => None,
        }
    }
}

pub(crate) fn extract_scheduled_signal(raw_config: &Value) -> Result<ScheduledSignal> {
    let Some(value) = raw_config
        .as_mapping()
        .and_then(|map| map.get(&Value::String("scheduled_pipeline_signal".into())))
    else {
        return Ok(ScheduledSignal::default());
    };
    match value.as_str() {
        Some("pipeline.trigger.type") => Ok(ScheduledSignal::TriggerType),
        Some("pipeline.schedule.name") => Ok(ScheduledSignal::ScheduleName),
        Some("none") => Ok(ScheduledSignal::None),
        _ => bail!(
            "`circleci: {{ scheduled_pipeline_signal: {} }}` must be `pipeline.trigger.type` (the default, for CircleCI Cloud), `pipeline.schedule.name` (for CircleCI Server) or `none` (for a project connected through GitLab, where scheduled pipelines then skip jobs that passed)",
            serde_yaml::to_string(value).unwrap_or_default().trim()
        ),
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SelfCheckOptions {
    pub(crate) enabled: bool,
    pub(crate) commit_on_diff: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct CheckoutConfig {
    pub(crate) shallow: bool,
    pub(crate) fetch_options: Option<String>,
    pub(crate) tag_fetch_options: Option<String>,
    pub(crate) clone_options: Option<String>,
    pub(crate) keyscan_github: bool,
    pub(crate) keyscan_gitlab: bool,
    pub(crate) keyscan_bitbucket: bool,
}

pub(crate) fn extract_setup_options(raw_config: &Value) -> Result<SetupOptions> {
    let mut options = SetupOptions::default();

    let Some(value) = raw_config
        .as_mapping()
        .and_then(|map| map.get(&Value::String("setup_options".into())))
    else {
        return Ok(options);
    };

    let Value::Mapping(map) = value else {
        bail!("setup_options must be a mapping")
    };

    if let Some(image) = map
        .get(&Value::String("image".into()))
        .and_then(Value::as_str)
    {
        options.image = Some(image.to_string());
    }

    if let Some(resource_class) = map
        .get(&Value::String("resource_class".into()))
        .and_then(Value::as_str)
    {
        options.resource_class = Some(resource_class.to_string());
    }

    for key in [
        "compile_cigen",
        "compile_repository",
        "compile_ref",
        "compile_path",
    ] {
        if map.contains_key(&Value::String(key.into())) {
            bail!(
                "setup_options.{key} is no longer supported: the setup job downloads the cigen release that generated the config, so every job hashes with the same binary. Remove it."
            );
        }
    }

    if let Some(on_fail) = map.get("on_fail") {
        options.on_fail = Some(extract_on_fail(on_fail)?);
    }

    if let Some(Value::Mapping(self_map)) = map.get(&Value::String("self_check".into())) {
        let enabled = self_map
            .get(&Value::String("enabled".into()))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let commit_on_diff = self_map
            .get(&Value::String("commit_on_diff".into()))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        options.self_check = Some(SelfCheckOptions {
            enabled,
            commit_on_diff,
        });
    }

    Ok(options)
}

/// `trust_branch_passes` (#1075): the reason every branch's code is trusted with the default
/// branch's skips, as `trust_inputs` gives its reason. Absent, the default branch reuses only its
/// own passes.
pub(crate) fn extract_trust_branch_passes(raw_config: &Value) -> Result<bool> {
    match raw_config.get("trust_branch_passes") {
        None => Ok(false),
        Some(Value::String(why)) if !why.trim().is_empty() => Ok(true),
        Some(other) => bail!(
            "`circleci: {{ trust_branch_passes }}` must say why every branch's code is trusted with the default branch's skips, as text: `trust_branch_passes: \"<why>\"`, found {}",
            serde_yaml::to_string(other).unwrap_or_default().trim()
        ),
    }
}

pub(crate) fn extract_checkout_config(raw_config: &Value) -> CheckoutConfig {
    let mut config = CheckoutConfig::default();

    let Some(value) = raw_config
        .as_mapping()
        .and_then(|map| map.get(&Value::String("checkout".into())))
    else {
        return config;
    };

    match value {
        Value::Bool(false) => {
            config.shallow = true;
        }
        Value::Mapping(map) => {
            if let Some(shallow) = map
                .get(&Value::String("shallow".into()))
                .and_then(Value::as_bool)
            {
                config.shallow = shallow;
            }

            if let Some(fetch_options) = map
                .get(&Value::String("fetch_options".into()))
                .and_then(Value::as_str)
            {
                config.fetch_options = Some(fetch_options.to_string());
            }

            if let Some(tag_fetch_options) = map
                .get(&Value::String("tag_fetch_options".into()))
                .and_then(Value::as_str)
            {
                config.tag_fetch_options = Some(tag_fetch_options.to_string());
            }

            if let Some(clone_options) = map
                .get(&Value::String("clone_options".into()))
                .and_then(Value::as_str)
            {
                config.clone_options = Some(clone_options.to_string());
            }

            if let Some(keyscan) = map.get(&Value::String("keyscan".into()))
                && let Value::Mapping(keyscan_map) = keyscan
            {
                if let Some(val) = keyscan_map
                    .get(&Value::String("github".into()))
                    .and_then(Value::as_bool)
                {
                    config.keyscan_github = val;
                }
                if let Some(val) = keyscan_map
                    .get(&Value::String("gitlab".into()))
                    .and_then(Value::as_bool)
                {
                    config.keyscan_gitlab = val;
                }
                if let Some(val) = keyscan_map
                    .get(&Value::String("bitbucket".into()))
                    .and_then(Value::as_bool)
                {
                    config.keyscan_bitbucket = val;
                }
            }
        }
        _ => {}
    }

    config
}

/// Orbs listed in `circleci: { orbs_without_pipeline_values: [...] }`: their commands read no
/// pipeline values, so a job that runs one can still skip (`pipeline_values.rs`). Each must be
/// pinned to an exact version in `orbs:`, since a moving version could start reading one; the
/// pin is part of the top-level `circleci:` block, which every job's hash covers.
pub(crate) type PinnedOrbs = std::collections::BTreeSet<String>;

pub(crate) fn extract_pinned_orbs(raw_config: &Value) -> Result<PinnedOrbs> {
    let mut pinned = PinnedOrbs::new();
    let Some(listed) = raw_config.get("orbs_without_pipeline_values") else {
        return Ok(pinned);
    };
    let Value::Sequence(listed) = listed else {
        bail!(
            "`circleci: {{ orbs_without_pipeline_values: ... }}` must be a list of orb names from `orbs:`"
        );
    };
    for orb in listed {
        let Some(orb) = orb.as_str() else {
            bail!(
                "`circleci: {{ orbs_without_pipeline_values: ... }}` must be a list of orb names from `orbs:`"
            );
        };
        let reference = raw_config
            .get("orbs")
            .and_then(|orbs| orbs.get(orb))
            .and_then(Value::as_str);
        let exact = reference
            .and_then(|reference| reference.rsplit_once('@'))
            .is_some_and(|(_, version)| {
                let parts: Vec<&str> = version.split('.').collect();
                parts.len() == 3
                    && parts
                        .iter()
                        .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
            });
        if !exact {
            bail!(
                "`circleci: {{ orbs_without_pipeline_values: [{orb}] }}` needs `{orb}` pinned to an exact version in `orbs:` (`{orb}: <namespace>/{orb}@1.2.3`), found {}: a moving version could start reading a pipeline value",
                reference.map_or("no such orb".to_string(), |r| format!("`{r}`"))
            );
        }
        pinned.insert(orb.to_string());
    }
    Ok(pinned)
}
