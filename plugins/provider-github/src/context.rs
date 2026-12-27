//! What every job and workflow in one generation shares: the config's commands, its service
//! definitions and the top-level `github:` block.
use crate::planner::shell_quote;
use anyhow::{Context as _, Result, bail};
use cigen::plugin::config_file::cigen_flags;
use cigen::plugin::protocol::{CigenSchema, CommandDefinition};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// How jobs get cigen onto the runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Install {
    /// Download the release with this version: the cigen that generated the workflow.
    Release { version: String },
    /// Take the `cigen-bin` artifact this job uploads.
    Job(String),
}

#[derive(Clone)]
pub(crate) struct Context<'a> {
    pub(crate) commands: &'a BTreeMap<String, CommandDefinition>,
    /// Top-level `services`, by name.
    pub(crate) services: Mapping,
    /// The top-level `github:` block, merged into every workflow's top level.
    pub(crate) workflow_defaults: Mapping,
    /// What generated `cigen` commands append to find the config (empty for the default names).
    pub(crate) config_flag: String,
    pub(crate) install: Install,
    /// The workflow being rendered sets `defaults.run.working-directory` (itself, or through
    /// the top-level `github:` block). Set per workflow.
    pub(crate) workflow_working_directory: bool,
    /// The workflow being rendered runs on `merge_group`, so `main` counts its merge groups'
    /// passes (`planner/queue.rs`). Set per workflow.
    pub(crate) merge_queue: bool,
    /// The workflow's own `permissions:`, if it sets them. Set per workflow.
    pub(crate) workflow_permissions: Option<serde_yaml::Value>,
    /// The workflow's `env` and `defaults` as text, which every job of it runs with, for what
    /// `main` after the queue may hand on (`planner/queue.rs`). Set per workflow.
    pub(crate) workflow_env_text: String,
    /// The pass-record store `skip: planner` workflows use (HTTP, or an S3 bucket), if the
    /// config names one; the GitHub Actions cache otherwise.
    pub(crate) pass_store: Option<PassStore>,
    /// Each workflow's `planner: { runs_on }` labels, from the core (empty for none sent).
    pub(crate) planner_runners: BTreeMap<String, Vec<String>>,
    /// `act: { node: true }`: jobs whose actions need Node install it under `act`.
    pub(crate) act_node: bool,
    /// The repository's default branch (`default_branch:`), which the default trigger runs on.
    pub(crate) default_branch: String,
    /// The folders of each workflow's sparse planner checkout (`planner: { checkout: sparse }`,
    /// `planner::sparse`), by workflow; a workflow whose planner checks out in full isn't here.
    pub(crate) planner_sparse: BTreeMap<String, Vec<String>>,
    /// Each workflow's `planner: { gate_name }`, the check its gate reports under; a workflow
    /// without one isn't here (#577).
    pub(crate) gate_names: BTreeMap<String, String>,
}

/// `pass_store:` from the config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PassStore {
    /// The HTTP store's URL, or `s3://<bucket>/<prefix>`
    pub(crate) url: String,
    pub(crate) generation: u32,
    pub(crate) s3: Option<S3Store>,
}

/// `pass_store: { s3 }`: the bucket's settings beyond its URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct S3Store {
    pub(crate) region: String,
    pub(crate) endpoint: Option<String>,
    /// Empty for the repository's default branch
    pub(crate) trusted_branches: Vec<String>,
    pub(crate) write_environment: String,
}

/// The repository's secrets with the bucket's read-only key; `write_environment`'s, of the same
/// names, hold the write key.
pub(crate) const S3_KEY_ID: &str = "CIGEN_S3_ACCESS_KEY_ID";
pub(crate) const S3_SECRET: &str = "CIGEN_S3_SECRET_ACCESS_KEY";

impl PassStore {
    /// The arguments `cigen plan` and `cigen record` take to reach the store, on one line.
    pub(crate) fn args(&self) -> String {
        let mut args = format!("--store-url {}", shell_quote(&self.url));
        if let Some(s3) = &self.s3 {
            args.push_str(&format!(" --s3-region {}", shell_quote(&s3.region)));
            // A number GitHub fills in; passes live under it, so repositories sharing a bucket
            // never read each other's. The runner's own variable, never a `${{ }}` pasted into
            // the script (#584).
            args.push_str(" --s3-repository \"$GITHUB_REPOSITORY_ID\"");
            if let Some(endpoint) = &s3.endpoint {
                args.push_str(&format!(" --s3-endpoint {}", shell_quote(endpoint)));
            }
        }
        if self.generation != 0 {
            args.push_str(&format!(" --generation {}", self.generation));
        }
        args
    }

    /// Whether the store reads the run's OIDC token (the HTTP store), so jobs that talk to it
    /// need `id-token: write`. A bucket takes keys instead.
    pub(crate) fn uses_oidc(&self) -> bool {
        self.s3.is_none()
    }

    /// The variables a step that talks to the store needs: the bucket's keys, as AWS's tools
    /// name them. In a job that names `write_environment`, its secrets replace the repository's.
    pub(crate) fn env(&self) -> Mapping {
        let mut env = Mapping::new();
        if self.s3.is_some() {
            for (variable, secret) in [
                ("AWS_ACCESS_KEY_ID", S3_KEY_ID),
                ("AWS_SECRET_ACCESS_KEY", S3_SECRET),
            ] {
                env.insert(
                    variable.into(),
                    Value::String(format!("${{{{ secrets.{secret} }}}}")),
                );
            }
        }
        env
    }
}

impl S3Store {
    /// The runs whose gate holds the write key and records: a push to a trusted branch. Never
    /// `pull_request_target`, `workflow_run` or `issue_comment`, which run on the default
    /// branch's ref but can build a pull request's code.
    pub(crate) fn trusted_push(&self) -> String {
        let refs = if self.trusted_branches.is_empty() {
            "github.ref == format('refs/heads/{0}', github.event.repository.default_branch)"
                .to_string()
        } else {
            let each: Vec<String> = self
                .trusted_branches
                .iter()
                .map(|branch| format!("github.ref == 'refs/heads/{branch}'"))
                .collect();
            if each.len() == 1 {
                each[0].clone()
            } else {
                format!("({})", each.join(" || "))
            }
        };
        format!("github.event_name == 'push' && {refs}")
    }
}

impl<'a> Context<'a> {
    /// `core_version` is the version of the cigen that is generating, from the handshake.
    pub(crate) fn from_schema(schema: &'a CigenSchema, core_version: &str) -> Result<Self> {
        // The core sends `services` and the top-level `github:` block's keys in one mapping.
        let mut raw = if schema.raw_config_yaml.trim().is_empty() {
            Mapping::new()
        } else {
            match serde_yaml::from_str(&schema.raw_config_yaml)
                .context("Failed to parse the top-level config")?
            {
                Value::Mapping(mapping) => mapping,
                Value::Null => Mapping::new(),
                other => bail!("Expected the top-level config to be a mapping, found {other:?}"),
            }
        };
        let services = match raw.remove("services") {
            Some(Value::Mapping(services)) => services,
            None | Some(Value::Null) => Mapping::new(),
            Some(other) => {
                bail!("`services` must be a mapping of names to services, found {other:?}")
            }
        };
        if raw.contains_key("jobs") {
            bail!(
                "The top-level `github:` block can't set `jobs`: cigen generates them. Define jobs under `workflows.<name>.jobs`."
            );
        }
        Ok(Self {
            act_node: schema.act_node,
            default_branch: match schema.default_branch.as_str() {
                "" => "main".to_string(),
                branch => branch.to_string(),
            },
            commands: &schema.commands,
            services,
            workflow_defaults: raw,
            config_flag: cigen_flags(&schema.config_file, &schema.base_dir)?,
            gate_names: schema
                .workflows
                .iter()
                .filter(|workflow| !workflow.planner_gate_name.is_empty())
                .map(|workflow| (workflow.id.clone(), workflow.planner_gate_name.clone()))
                .collect(),
            planner_sparse: schema
                .workflows
                .iter()
                .filter(|workflow| workflow.planner_sparse_checkout)
                .map(|workflow| {
                    let set = crate::planner::sparse_set(
                        &schema.config_file,
                        &schema.base_dir,
                        &schema.planner_reads,
                    );
                    (workflow.id.clone(), set)
                })
                .collect(),
            install: install(schema, core_version)?,
            workflow_working_directory: false,
            merge_queue: false,
            workflow_permissions: None,
            workflow_env_text: String::new(),
            pass_store: (!schema.pass_store_url.is_empty()).then(|| PassStore {
                url: schema.pass_store_url.clone(),
                generation: schema.pass_store_generation,
                s3: schema.pass_store_s3.as_ref().map(|s3| S3Store {
                    region: s3.region.clone(),
                    endpoint: (!s3.endpoint.is_empty()).then(|| s3.endpoint.clone()),
                    trusted_branches: s3.trusted_branches.clone(),
                    write_environment: s3.write_environment.clone(),
                }),
            }),
            planner_runners: schema
                .workflows
                .iter()
                .map(|workflow| (workflow.id.clone(), workflow.planner_runs_on.clone()))
                .collect(),
        })
    }
}

impl Context<'_> {
    /// The folders of workflow `workflow`'s sparse planner checkout; empty for a full one.
    pub(crate) fn planner_sparse(&self, workflow: &str) -> &[String] {
        self.planner_sparse.get(workflow).map_or(&[], Vec::as_slice)
    }

    /// The `runs-on` of workflow `workflow`'s planner and gate, which share it so the gate saves
    /// pass markers from the kind of runner the planner looks them up from: one label as a
    /// string, several as a list, `ubuntu-latest` when the config sets none.
    pub(crate) fn planner_runs_on(&self, workflow: &str) -> Value {
        match self.planner_runners.get(workflow).map(Vec::as_slice) {
            None | Some([]) => Value::from(cigen::schema::DEFAULT_PLANNER_RUNNER),
            Some([one]) => Value::from(one.as_str()),
            Some(many) => Value::Sequence(
                many.iter()
                    .map(|label| Value::from(label.as_str()))
                    .collect(),
            ),
        }
    }
}

fn install(schema: &CigenSchema, core_version: &str) -> Result<Install> {
    if !schema.cigen_install_job.is_empty() {
        return Ok(Install::Job(schema.cigen_install_job.clone()));
    }
    let is_version = cigen::plugin::install::is_release_version(core_version);
    if !is_version {
        bail!("The core sent `{core_version}` as its version, which can't name a cigen release");
    }
    Ok(Install::Release {
        version: core_version.to_string(),
    })
}
