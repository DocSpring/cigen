//! Every environment a job's steps start with, as each provider builds it: the job's `env:`,
//! then GitHub's `env:` in the job's, its workflow's and the top-level `github:` block, and
//! CircleCI's `circleci: { environment }`, which the CircleCI provider merges into the job's
//! `environment`. Checks of what an `env:` sets read every source through here, so none is
//! missed.
//!
//! What cigen can't see stays unseen: a CircleCI context's or project's variables, and a
//! self-hosted runner's own environment.

use crate::schema::{CigenConfig, Job};
use std::collections::BTreeMap;

/// One source of variables: each name, with its value when it's a string.
pub(super) type Layer = BTreeMap<String, Option<String>>;

/// A mapping's string-keyed entries as a [`Layer`].
fn layer(mapping: Option<&serde_yaml::Value>) -> Layer {
    (mapping
        .and_then(serde_yaml::Value::as_mapping)
        .into_iter()
        .flatten())
    .filter_map(|(key, value)| {
        Some((
            key.as_str()?.to_string(),
            value.as_str().map(str::to_string),
        ))
    })
    .collect()
}

/// The job's environment for each provider the config names (GitHub's when it names none), each
/// most specific first.
pub(super) fn providers(config: &CigenConfig, job: &Job) -> Vec<Vec<Layer>> {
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
        let mut layers = vec![own.clone()];
        layers.extend(blocks.iter().flatten().map(|block| layer(block.get("env"))));
        layers
    };
    let circleci = || {
        let environment = (job.circleci.as_ref()).and_then(|block| block.get("environment"));
        vec![own.clone(), layer(environment)]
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
pub(super) fn every(providers: &[Vec<Layer>]) -> Vec<(String, Option<String>)> {
    let mut all: Vec<_> = (providers.iter().flatten().flatten())
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    all.sort();
    all.dedup();
    all
}
