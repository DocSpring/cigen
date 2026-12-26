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
    let warnings = crate::outputs_warnings::warnings(&context)?;
    let mut fragments = Vec::new();

    // 1. Generate .circleci/config.yml (setup workflow)
    let setup_config = generate_setup_config(&context)?;
    crate::tags::check(&setup_config, ".circleci/config.yml")?;
    // CircleCI reads YAML 1.1: quote the strings it would read as booleans or numbers.
    let setup_yaml = cigen::yaml11::quote_for_yaml11(&serde_yaml::to_string(&setup_config)?)?;

    if let Err(e) = validate_config_content(&setup_yaml) {
        bail!("Validation failed for setup config\nError: {}", e);
    }

    fragments.push(Fragment {
        path: ".circleci/config.yml".to_string(),
        content: setup_yaml,
        strategy: 0, // Replace
        format: "yaml".to_string(),
        order: 0,
    });

    // 2. Generate .circleci/main.yml (main workflow)
    let main_config = generate_main_config(&context)?;
    crate::tags::check(&main_config, ".circleci/main.yml")?;
    let main_yaml = cigen::yaml11::quote_for_yaml11(&serde_yaml::to_string(&main_config)?)?;
    validate_config_content(&main_yaml).context("Validation failed for main config")?;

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
        validate_config_content(&yaml)
            .context("Validation failed for the config without flag-gated jobs")?;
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

pub(crate) fn validate_config_content(content: &str) -> Result<()> {
    tracing::info!("Starting validation for content length: {}", content.len());
    // Check for circleci CLI
    if Command::new("circleci")
        .arg("version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_err()
    {
        tracing::warn!("[DEBUG] circleci CLI not found, skipping validation");
        return Ok(()); // Skip if not installed
    }

    let mut child = Command::new("circleci")
        .arg("config")
        .arg("validate")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(content.as_bytes())?;
    }

    let output = child.wait_with_output()?;
    tracing::info!("[DEBUG] CircleCI validate status: {:?}", output.status);

    if !output.stdout.is_empty() {
        tracing::warn!("{}", String::from_utf8_lossy(&output.stdout));
    }
    if !output.stderr.is_empty() {
        tracing::warn!("{}", String::from_utf8_lossy(&output.stderr));
    }

    if !output.status.success() {
        bail!("CircleCI validation failed");
    }

    Ok(())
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
