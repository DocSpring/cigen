//! Builds both CircleCI files from the schema: the setup config and the continued main config.
use crate::conditions::WorkflowRunCondition;
use crate::main_config::generate_main_config;
use crate::options::{
    CheckoutConfig, PinnedOrbs, ScheduledSignal, ServiceDefinition, SetupOptions,
    extract_checkout_config, extract_pinned_orbs, extract_scheduled_signal, extract_services,
    extract_setup_options,
};
use crate::setup_config::generate_setup_config;
use anyhow::{Context, Result, bail};
use cigen::plugin::config_file::cigen_flags;
use cigen::plugin::protocol::{CigenSchema, Diagnostic, Fragment, JobDefinition};
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Clone, Debug)]
pub(crate) struct JobVariant<'a> {
    pub(crate) variant_name: String,
    pub(crate) job: &'a JobDefinition,
}

pub(crate) struct CircleciContext<'a> {
    pub(crate) schema: &'a CigenSchema,
    pub(crate) setup_options: SetupOptions,
    pub(crate) checkout: CheckoutConfig,
    pub(crate) services: BTreeMap<String, ServiceDefinition>,
    pub(crate) workflow_conditions: BTreeMap<String, Vec<WorkflowRunCondition>>,
    /// Each workflow's `triggers:`, by workflow id (`triggers.rs`).
    pub(crate) triggers: BTreeMap<String, cigen::schema::Triggers>,
    pub(crate) raw_config: Value,
    /// What tells the setup job a pipeline is scheduled, so it plans nothing away.
    pub(crate) scheduled_signal: ScheduledSignal,
    /// What generated `cigen` commands append to find the config (empty for the default names).
    pub(crate) config_flag: String,
    /// The cigen release jobs install: the version that is generating.
    pub(crate) version: String,
    /// Orbs whose commands read no pipeline values (`orbs_without_pipeline_values`).
    pub(crate) orbs_without_pipeline_values: PinnedOrbs,
    /// The pipeline values each job uses, and the jobs that always run (`pipeline_values.rs`).
    pub(crate) pipeline: crate::pipeline_values::PipelineUses,
    /// An HTTP pass-record store (`pass_store: { url }`), in place of the CircleCI cache.
    pub(crate) store: Option<Store>,
    /// `circleci: { trust_branch_passes: "<why>" }` (#1075): on the default branch, the setup job
    /// also reuses a pass recorded on any branch for the same hash.
    pub(crate) trust_branch_passes: bool,
    /// The folders of the setup job's sparse checkout (`planner: { checkout: sparse }`,
    /// `sparse.rs`); empty for a full one.
    pub(crate) planner_sparse: Vec<String>,
}

/// An HTTP pass-record store: the setup job looks every planned job up in it, and `cigen_gate`
/// records the jobs that passed (`store.rs`).
#[derive(Clone, Debug)]
pub(crate) struct Store {
    pub(crate) url: String,
    pub(crate) generation: u32,
}

/// `core_version` is the version of the cigen that is generating, from the handshake.
pub(crate) fn build_circleci_fragments(
    schema: &CigenSchema,
    core_version: &str,
) -> Result<(Vec<Fragment>, Vec<Diagnostic>)> {
    let context = build_context(schema, core_version)?;
    let mut warnings = crate::outputs_warnings::warnings(&context)?;
    let mut fragments = Vec::new();

    // 1. Generate .circleci/config.yml (setup workflow)
    let setup_config = generate_setup_config(&context)?;
    crate::tags::check(&setup_config, ".circleci/config.yml")?;
    // CircleCI reads YAML 1.1: quote the strings it would read as booleans or numbers.
    let setup_yaml = cigen::yaml11::quote_for_yaml11(&serde_yaml::to_string(&setup_config)?)?;

    validate(&setup_yaml, "setup config", &mut warnings)?;

    fragments.push(Fragment {
        path: ".circleci/config.yml".to_string(),
        content: setup_yaml,
        strategy: 0, // Replace
        format: "yaml".to_string(),
        order: 0,
    });

    // 2. Generate .circleci/main.yml (the continued config)
    let main_config = generate_main_config(&context)?;
    crate::tags::check(&main_config, ".circleci/main.yml")?;
    let main_yaml = cigen::yaml11::quote_for_yaml11(&serde_yaml::to_string(&main_config)?)?;
    validate(&main_yaml, "main config", &mut warnings)?;

    fragments.push(Fragment {
        path: ".circleci/main.yml".to_string(),
        content: main_yaml,
        strategy: 0, // Replace
        format: "yaml".to_string(),
        order: 0,
    });

    // The job graph the setup job's plan reads (`plan_graph.rs`).
    let variants = crate::setup_config::all_job_variants(&context)?;
    if let Some(yaml) = crate::plan_graph::Graph::of(&context, &variants)?.yaml()? {
        fragments.push(Fragment {
            path: crate::plan_graph::GRAPH.to_string(),
            content: yaml,
            strategy: 0, // Replace
            format: "yaml".to_string(),
            order: 0,
        });
    }

    // 3. With flag-gated jobs, the continued config without them: what the setup job continues
    // with when it can't establish the commit's flags, or can't plan.
    if crate::flag_gates::any(schema) {
        let ungated = crate::flag_gates::without_gated(schema);
        let ungated_context = build_context(&ungated, core_version)?;
        let config = generate_main_config(&ungated_context)?;
        crate::tags::check(&config, crate::flag_gates::UNGATED)?;
        let yaml = cigen::yaml11::quote_for_yaml11(&serde_yaml::to_string(&config)?)?;
        validate(&yaml, "config without flag-gated jobs", &mut warnings)?;
        fragments.push(Fragment {
            path: crate::flag_gates::UNGATED.to_string(),
            content: yaml,
            strategy: 0, // Replace
            format: "yaml".to_string(),
            order: 0,
        });
    }

    Ok((fragments, warnings))
}

/// The context for generating `schema`'s CircleCI configs. `core_version` is the version of the
/// cigen that is generating.
impl CircleciContext<'_> {
    /// The repository's default branch (`default_branch:`, else `main`): the branch whose passes
    /// and outputs a pipeline looks up after its own branch's.
    pub(crate) fn default_branch(&self) -> &str {
        match self.schema.default_branch.as_str() {
            "" => "main",
            branch => branch,
        }
    }
}

fn build_context<'a>(schema: &'a CigenSchema, core_version: &str) -> Result<CircleciContext<'a>> {
    if !schema.cigen_install_job.is_empty() {
        bail!(
            "`cigen_install: {{ job: {} }}` is for GitHub Actions only. On CircleCI the setup job and every job download the cigen release that generated the config; remove `cigen_install` or set it to `release`.",
            schema.cigen_install_job
        );
    }
    if !cigen::plugin::install::is_release_version(core_version) {
        bail!("The core sent `{core_version}` as its version, which can't name a cigen release");
    }
    let mut raw_config: Value = serde_yaml::from_str(&schema.raw_config_yaml)
        .context("Failed to parse raw configuration from schema")?;
    let scheduled_signal = extract_scheduled_signal(&raw_config)?;
    let triggers = crate::triggers::extract(schema, scheduled_signal)?;
    crate::triggers::add_manual_parameters(&mut raw_config, &triggers)?;
    crate::flag_gates::add_parameter(&mut raw_config, schema)?;
    crate::setup_config::add_setup_parameters(&mut raw_config, &schema.placement_force_default)?;

    let orbs_without_pipeline_values = extract_pinned_orbs(&raw_config)?;
    let trust_branch_passes = crate::options::extract_trust_branch_passes(&raw_config)?;
    let mut context = CircleciContext {
        schema,
        setup_options: extract_setup_options(&raw_config)?,
        checkout: extract_checkout_config(&raw_config),
        scheduled_signal,
        services: extract_services(&raw_config),
        workflow_conditions: extract_workflow_conditions(schema)?,
        triggers,
        raw_config,
        config_flag: cigen_flags(&schema.config_file, &schema.base_dir)?,
        version: core_version.to_string(),
        orbs_without_pipeline_values,
        pipeline: Default::default(),
        store: store(schema)?,
        trust_branch_passes,
        // One setup job plans every workflow, so only the top-level `planner:` can set it, and
        // each workflow carries the same value.
        planner_sparse: if schema
            .workflows
            .iter()
            .any(|workflow| workflow.planner_sparse_checkout)
        {
            crate::sparse::sparse_set(&schema.config_file, &schema.base_dir, &schema.planner_reads)
        } else {
            Vec::new()
        },
    };
    if context.trust_branch_passes && context.store.is_some() {
        bail!(
            "`circleci: {{ trust_branch_passes }}` reuses passes from the CircleCI cache, which every branch shares, but `pass_store` keeps them in an HTTP store, which decides itself which passes a pipeline may reuse: remove one of the two"
        );
    }
    context.pipeline = crate::pipeline_values::scan_jobs(&context)?;

    Ok(context)
}

/// The HTTP store `pass_store` names, if any. `cigen validate` refuses a bucket on CircleCI first.
fn store(schema: &CigenSchema) -> Result<Option<Store>> {
    let url = &schema.pass_store_url;
    if url.is_empty() {
        return Ok(None);
    }
    if url.starts_with("s3://") {
        bail!(
            "an S3 pass store doesn't work on CircleCI yet: use an HTTP pass-record store (`pass_store: {{ url }}`)"
        );
    }
    Ok(Some(Store {
        url: url.clone(),
        generation: schema.pass_store_generation,
    }))
}

/// The marker CircleCI's compiler puts on a config it read and found invalid. Any other failure
/// (no network, no token, or another program named `circleci`, such as the agent helper inside a
/// CircleCI job, which exits without reading its input) means the CLI couldn't validate.
const INVALID_CONFIG: &str = "ERROR IN CONFIG FILE";

/// The code of the warning that the CircleCI CLI couldn't validate the generated configs.
const CANT_VALIDATE: &str = "CIRCLECI_CLI_COULDNT_VALIDATE";

/// `content` checked with the CircleCI CLI, as [`validate_config_content`] does, with a CLI that
/// couldn't validate it added to `warnings` once. After that the CLI isn't asked again.
fn validate(content: &str, what: &str, warnings: &mut Vec<Diagnostic>) -> Result<()> {
    if warnings.iter().any(|warning| warning.code == CANT_VALIDATE) {
        return Ok(());
    }
    // The verdict goes in the message itself: a plugin's error shows only its outermost text.
    let verdict = validate_config_content(content)
        .map_err(|error| anyhow::anyhow!("Validation failed for {what}: {error:#}"))?;
    if let Some(message) = verdict {
        warnings.push(Diagnostic {
            level: cigen::plugin::protocol::diagnostic::Level::Warning as i32,
            code: CANT_VALIDATE.to_string(),
            title: "the CircleCI CLI couldn't validate the generated configs".to_string(),
            message,
            fix_hint: "Run `circleci config validate` on them where the CircleCI CLI works, or \
                       ignore this inside a CircleCI job, whose `circleci` is the agent's helper."
                .to_string(),
            loc: None,
        });
    }
    Ok(())
}

/// `content` checked with `circleci config validate`, when a CircleCI CLI is on `PATH`. Only a
/// verdict that the config is invalid fails. A CLI that can't validate gives the warning's text,
/// so it never stops `cigen generate`.
pub(crate) fn validate_config_content(content: &str) -> Result<Option<String>> {
    let Some(cli) = circleci_cli() else {
        tracing::debug!("no circleci CLI on PATH, skipping validation");
        return Ok(None);
    };
    match run_validate(&cli, content) {
        Ok(output) if output.status.success() => Ok(None),
        Ok(output) => {
            let said = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            if said.contains(INVALID_CONFIG) {
                bail!("CircleCI validation failed:\n{}", said.trim());
            }
            Ok(Some(format!(
                "couldn't validate with {}: {}",
                cli.display(),
                one_line(&said, output.status)
            )))
        }
        Err(error) => Ok(Some(format!(
            "couldn't validate with {}: {error:#}",
            cli.display()
        ))),
    }
}

/// The `circleci` on `PATH`, when it answers `circleci version`.
fn circleci_cli() -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    let cli = std::env::split_paths(&path)
        .map(|dir| dir.join("circleci"))
        .find(|file| file.is_file())?;
    Command::new(&cli)
        .arg("version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()
        .filter(|status| status.success())
        .map(|_| cli)
}

/// `circleci config validate -` on `content`. A CLI that exits before reading all of it (a
/// broken pipe) is an error here, so the caller warns.
fn run_validate(cli: &std::path::Path, content: &str) -> Result<std::process::Output> {
    let mut child = Command::new(cli)
        .args(["config", "validate", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("starting it")?;
    let written = child
        .stdin
        .take()
        .map(|mut stdin| stdin.write_all(content.as_bytes()));
    let output = child.wait_with_output().context("waiting for it")?;
    if let Some(Err(error)) = written {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "it stopped before reading the config ({error}){}",
            if stderr.trim().is_empty() {
                String::new()
            } else {
                format!(": {}", stderr.trim())
            }
        );
    }
    Ok(output)
}

/// What a CLI that couldn't validate said, on one line, or its exit status when it said nothing.
fn one_line(said: &str, status: std::process::ExitStatus) -> String {
    let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
    if said.is_empty() {
        format!("it exited with {status} and said nothing")
    } else {
        said
    }
}

pub(crate) fn extract_workflow_conditions(
    schema: &CigenSchema,
) -> Result<BTreeMap<String, Vec<WorkflowRunCondition>>> {
    let mut map = BTreeMap::new();
    for workflow in &schema.workflows {
        let mut conditions = Vec::new();
        for proto_cond in &workflow.run_when {
            conditions.push(WorkflowRunCondition::from_proto(proto_cond)?);
        }
        map.insert(workflow.id.clone(), conditions);
    }
    Ok(map)
}
