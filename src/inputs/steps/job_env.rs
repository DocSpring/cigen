//! Every environment a job's steps start with, as each provider builds it, in groups from most to
//! least specific. GitHub: the job's `env:`, then `env:` in the job's, its workflow's and the
//! top-level `github:` block, a group each. CircleCI: the job's `env:`, its
//! `circleci: { environment }` (which the provider merges into the job's `environment`) and its
//! first docker image's `environment` are one group, since which wins between the job's and the
//! image's isn't a rule cigen relies on; then its executor's `environment` and first image's.
//! Checks of what an `env:` sets read every source through here, so none is missed.
//!
//! An executor that isn't in the top-level `circleci: { executors }` (an orb's, or one cigen
//! can't name) may set anything: its group is unseen. What cigen can't see at all stays unseen
//! too: a CircleCI context's or project's variables, and a self-hosted runner's own
//! environment.

use super::Walk;
use crate::schema::{CigenConfig, Job};
use anyhow::Result;
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};

/// One source of variables: each name, with its value when it's a string.
pub(super) type Layer = BTreeMap<String, Option<String>>;

/// Sources of the same rank: where two set one variable differently, cigen can't tell which wins.
#[derive(Debug, Clone, Default)]
pub(super) struct Group {
    pub(super) layers: Vec<Layer>,
    /// Whether the group may set variables cigen can't see.
    pub(super) unseen: bool,
}

impl Group {
    fn of(layers: Vec<Layer>) -> Self {
        Group {
            layers,
            unseen: false,
        }
    }
}

/// A mapping's string-keyed entries as a [`Layer`].
fn layer(mapping: Option<&Value>) -> Layer {
    (mapping.and_then(Value::as_mapping).into_iter().flatten())
        .filter_map(|(key, value)| {
            Some((
                key.as_str()?.to_string(),
                value.as_str().map(str::to_string),
            ))
        })
        .collect()
}

/// The `environment` of `block`'s first docker image, the one steps run in.
fn image_env(block: Option<&Value>) -> Layer {
    layer(block.and_then(|block| block.get("docker")?.get(0)?.get("environment")))
}

/// The group of the CircleCI executor `job` names, if it names one.
fn executor(config: &CigenConfig, job: &Job) -> Option<Group> {
    let named = (job.circleci.as_ref())
        .and_then(|block| block.get("executor"))
        .map(|executor| match executor {
            Value::String(name) => Some(name.clone()),
            Value::Mapping(map) => map.get("name")?.as_str().map(str::to_string),
            _ => None,
        })?;
    let found = named.and_then(|name| {
        (config.circleci.as_ref())?
            .get("executors")?
            .get(name.as_str())
            .cloned()
    });
    Some(match found {
        // Its parameters may fill its values: a `<< >>` makes one unreadable (`literal`).
        Some(found) => Group::of(vec![
            layer(found.get("environment")),
            image_env(Some(&found)),
        ]),
        None => Group {
            layers: Vec::new(),
            unseen: true,
        },
    })
}

/// The job's environment for each provider the config names (GitHub's when it names none), each
/// as groups, most specific first.
pub(super) fn providers(config: &CigenConfig, job: &Job) -> Vec<Vec<Group>> {
    let own: Layer = (job.env.iter())
        .map(|(key, value)| (key.clone(), Some(value.clone())))
        .collect();
    let workflow = (job.workflow.as_ref()).and_then(|name| config.workflows.get(name));
    let github = || {
        let blocks = [
            job.github.as_ref(),
            workflow.and_then(|workflow| workflow.github.as_ref()),
            config.github.as_ref(),
        ];
        let mut groups = vec![Group::of(vec![own.clone()])];
        groups.extend(
            (blocks.iter().flatten()).map(|block| Group::of(vec![layer(block.get("env"))])),
        );
        groups
    };
    let circleci = || {
        let block = job
            .circleci
            .as_ref()
            .map(|block| Value::Mapping(block.clone()));
        let environment = block.as_ref().and_then(|block| block.get("environment"));
        let mut groups = vec![Group::of(vec![
            own.clone(),
            layer(environment),
            image_env(block.as_ref()),
        ])];
        groups.extend(executor(config, job));
        groups
    };
    let mut found = Vec::new();
    for provider in &config.providers {
        match provider.as_str() {
            "circleci" => found.push(circleci()),
            _ => found.push(github()),
        }
    }
    if found.is_empty() {
        found.push(github());
    }
    found
}

/// Every variable any source sets, for checks of what an `env:` may set at all.
pub(super) fn every(providers: &[Vec<Group>]) -> Vec<(String, Option<String>)> {
    let mut all: Vec<_> = (providers.iter().flatten())
        .flat_map(|group| group.layers.iter().flatten())
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    all.sort();
    all.dedup();
    all
}

impl Walk<'_> {
    /// Reads each variable of `providers` that isn't among those `read` from an `env:` already
    /// (CircleCI's `environment` of the job, its image and its executor), each as a job key the
    /// job's `trust_inputs:` can name (`env.HOME`).
    pub(super) fn other_env(
        &mut self,
        providers: &[Vec<Group>],
        read: &BTreeSet<(String, Option<String>)>,
        job_at: &[String],
    ) -> Result<()> {
        for (key, value) in every(providers) {
            if read.contains(&(key.clone(), value.clone())) {
                continue;
            }
            let at = [job_at, &["circleci".to_string()]].concat();
            let origin = self.policy.job_key(&format!("env.{key}"), at);
            self.as_origin(origin, |walk| {
                walk.env_vars([(key.as_str(), value.as_deref())]);
                Ok(())
            })?;
        }
        Ok(())
    }
}
