//! The setup job: installs cigen, hashes the planned jobs, looks up their passes and continues
//! with the main config minus the jobs that passed (`cigen plan`, `passes.rs`).
use crate::context::{CircleciContext, JobVariant};
use crate::flag_steps;
use crate::install::install_step;
use crate::job::build_checkout_invocation;
use crate::options::{ScheduledSignal, SelfCheckOptions};
use crate::passes::{is_planned, lookup_step, pipeline_value_args, plan_job_arg};
use crate::yaml::run_step;
use anyhow::Result;
use serde_yaml::{Mapping, Value};

/// The setup job's and the gate's image, and the one a job with no `image` runs on: CircleCI's
/// base image, which has curl and jq for the continuation orb. Changing it ships in a new cigen
/// release, and every job hash starts with the cigen version (`src/hashing/hasher.rs`), so jobs
/// that run on it run again rather than skip on a pass from the old image.
pub(crate) const SETUP_IMAGE: &str = "cimg/base:2026.11";

pub(crate) fn build_setup_job(
    context: &CircleciContext,
    job_variants: &[JobVariant],
) -> Result<Value> {
    let mut job = setup_executor(context);

    let planned: Vec<_> = job_variants
        .iter()
        .map(|variant| variant.job)
        .filter(|job| is_planned(job, context))
        .collect();
    let mut steps = if context.planner_sparse.is_empty() {
        vec![build_checkout_invocation(&context.checkout)]
    } else {
        crate::sparse::checkout_steps(&context.checkout, &context.planner_sparse)
    };
    steps.push(install_step(&context.version));
    if let Some(self_check) = context
        .setup_options
        .self_check
        .as_ref()
        .filter(|cfg| cfg.enabled)
    {
        steps.push(build_self_check_step(self_check));
    }
    // Before the hashes: a placed job hashes as its form.
    if crate::placements::any(context) {
        steps.push(crate::placements::place_step(context));
    }
    if !planned.is_empty() {
        steps.push(hash_jobs_step(&planned, context));
        // With a pass store, `cigen plan` looks them all up itself.
        if context.store.is_none() {
            steps.extend(planned.iter().map(|job| lookup_step(job)));
        }
    }
    // The edges a job consumes nothing over: a job in its `after` may stay out while it runs.
    // Job names are only letters, digits, `_` and `-`, so they need no quoting.
    let mut after: Vec<String> = job_variants
        .iter()
        .flat_map(|variant| {
            variant
                .job
                .after
                .iter()
                .map(|after| format!(" --after {}={after}", variant.variant_name))
        })
        .collect();
    // The edges a job restores its need's outputs over, so the need may skip while it runs.
    // Only the producers a job takes outputs from: every other edge holds its need.
    for variant in job_variants {
        for producer in crate::outputs::received(variant.job, context)? {
            after.push(format!(
                " --restores {}={}",
                variant.variant_name, producer.id
            ));
        }
    }
    let store = context
        .store
        .as_ref()
        .map(|store| {
            format!(
                " --store-url '{}' --generation {}",
                store.url.replace('\'', "'\\''"),
                store.generation
            )
        })
        .unwrap_or_default();
    // Every plan continues with each placed job's form in its place.
    after.push(crate::placements::plan_args(context));
    after.push(crate::placements::when_placed_args(context));
    if context.schema.commit_flags {
        let manual: Vec<String> = (context.triggers.iter())
            .filter(|(_, triggers)| triggers.manual)
            .map(|(workflow, _)| workflow.clone())
            .collect();
        let limited = context.schema.jobs.iter().any(|job| job.limited);
        // `changed_from_main:` (#836): the jobs with inputs have baselines; the rest follow them.
        let marked: Vec<&str> = (context.schema.jobs.iter())
            .filter(|job| job.changed_from_main && planned.iter().any(|p| p.id == job.id))
            .map(|job| job.id.as_str())
            .collect();
        let baselines = context.schema.jobs.iter().any(|job| job.changed_from_main);
        if baselines {
            steps.extend(crate::baseline_steps::steps(
                &marked,
                context.scheduled_signal,
                context.store.as_ref(),
            ));
        }
        steps.push(flag_steps::flags_step(
            &context.config_flag,
            &context.schema.flag_parameters,
            limited.then_some((context.scheduled_signal, manual.as_slice())),
            baselines,
        ));
        steps.push(flag_steps::flagged_plan_step(
            context.scheduled_signal,
            &after.concat(),
            &store,
            crate::flag_gates::fallback(context.schema),
            crate::tag_pipelines::any(&context.triggers),
        ));
    } else {
        steps.push(plan_step(
            context.scheduled_signal,
            &format!("{}{store}", after.concat()),
            crate::tag_pipelines::any(&context.triggers),
            &every_job(context),
        ));
    }
    // Planned or not, the jobs that run in an image built in the workflow get this commit's tag.
    if job_variants
        .iter()
        .any(|variant| variant.job.env.contains_key(IMAGE_TEMPLATE_VAR))
    {
        steps.push(fill_images_step());
    }
    steps.extend(crate::continuation::build_continuation_steps(
        &context.raw_config,
    )?);
    if context.schema.commit_flags {
        steps.push(flag_steps::check_step());
    }
    job.insert("steps".into(), Value::Sequence(steps));
    Ok(Value::Mapping(job))
}

/// The setup job's image and resource class. A recorder job runs in them too, so it hashes
/// where the setup job did.
pub(crate) fn setup_executor(context: &CircleciContext) -> Mapping {
    let mut job = Mapping::new();
    let image = context
        .setup_options
        .image
        .clone()
        .unwrap_or_else(|| SETUP_IMAGE.to_string());
    let mut image_map = Mapping::new();
    image_map.insert("image".into(), image.into());
    job.insert(
        "docker".into(),
        Value::Sequence(vec![Value::Mapping(image_map)]),
    );
    if let Some(resource_class) = &context.setup_options.resource_class {
        job.insert("resource_class".into(), resource_class.clone().into());
    }
    job
}

/// Writes each planned job's hash for the lookups. If `cigen plan` fails, every job gets a
/// value no pass is recorded under, so each lookup misses and the jobs run.
fn hash_jobs_step(
    planned: &[&cigen::plugin::protocol::JobDefinition],
    context: &CircleciContext,
) -> Value {
    let config_flag = &context.config_flag;
    let args: Vec<String> = planned.iter().map(|job| plan_job_arg(job)).collect();
    let config_ids: Vec<&str> = planned.iter().map(|job| job.config_id.as_str()).collect();
    let (read, values) = pipeline_value_args(context, &config_ids);
    let placements = crate::placements::plan_args(context);
    let mut command = format!(
        "set -eu
{read}dir=\"${{MOCKCI_TMP:-/tmp}}/cigen/hashes\"
mkdir -p \"$dir\"
cigen plan --hash-dir \"$dir\" {}{values}{placements}{config_flag} || echo \"cigen plan failed, so every job runs\"
",
        args.join(" ")
    );
    for job in planned {
        command.push_str(&format!(
            "[ -s \"$dir/{0}\" ] || echo \"unplanned-$CIRCLE_BUILD_NUM\" > \"$dir/{0}\"\n",
            job.id
        ));
    }
    run_step("Hash jobs", &command, None)
}

/// The variable cigen's loader sets in the `environment` of a job with `image_output`
/// (`cigen::config::built_images::TEMPLATE_VAR`).
const IMAGE_TEMPLATE_VAR: &str = "CIGEN_IMAGE_TEMPLATE";

/// Fills in the tags of the images built in the workflow in the config the setup job continues
/// with. It fails the setup job when a tag can't be filled in, rather than continue with one
/// nobody pushed.
fn fill_images_step() -> Value {
    run_step(
        "Fill in image tags",
        "set -eu\ncigen plan --circleci-fill-images .circleci/planned.yml --hash-dir \"${MOCKCI_TMP:-/tmp}/cigen/hashes\"\n",
        None,
    )
}

/// Continues with every job: main.yml as it is, or with placements, planned with no passes so
/// each placed job's form takes its place.
fn every_job(context: &CircleciContext) -> String {
    let copy = "cp .circleci/main.yml .circleci/planned.yml";
    if !crate::placements::any(context) {
        return copy.to_string();
    }
    format!(
        "cigen plan --circleci-continue .circleci/main.yml --passed \"${{MOCKCI_TMP:-/tmp}}/cigen/none\"{}{} --output .circleci/planned.yml || {copy}",
        crate::placements::plan_args(context),
        crate::placements::when_placed_args(context),
    )
}

/// Writes the config to continue with. `skip_cache`, a scheduled pipeline (which exists to catch
/// what changed outside the inputs, so it never skips), a tag pipeline (`tag_pipelines.rs`) or a
/// failed plan continues with every job.
fn plan_step(scheduled: ScheduledSignal, after: &str, tags: bool, every: &str) -> Value {
    let (read, scheduled) = scheduled.test().unzip();
    let (read_tag, tag) = crate::tag_pipelines::plan_test(tags, every);
    let read = format!("{}{read_tag}", read.unwrap_or_default());
    let scheduled = scheduled
        .map(|test| {
            format!(
                "elif {test}; then
  echo \"A scheduled pipeline, so every job runs\"
  {every}
"
            )
        })
        .unwrap_or_default();
    let command = format!(
        r#"set -eu
{read}if [ "<< pipeline.parameters.skip_cache >>" = "true" ]; then
  echo "skip_cache is set, so every job runs"
  {every}
{scheduled}{tag}else
  cigen plan --circleci-continue .circleci/main.yml --passed "${{MOCKCI_TMP:-/tmp}}/cigen/passed" --hash-dir "${{MOCKCI_TMP:-/tmp}}/cigen/hashes"{after} --output .circleci/planned.yml \
    || {{ echo "WARNING: cigen plan failed, so skipping is off for this pipeline: every job runs"; cp .circleci/main.yml .circleci/planned.yml; }}
fi
"#
    );
    run_step("Plan jobs", &command, None)
}

pub(crate) fn build_self_check_step(options: &SelfCheckOptions) -> Value {
    let mut lines = vec![
        "set -eu".to_string(),
        "cp -f .circleci/config.yml .circleci/config.yml.bak".to_string(),
        "cigen generate".to_string(),
        "if ! diff -q .circleci/config.yml .circleci/config.yml.bak > /dev/null 2>&1; then"
            .to_string(),
    ];
    if options.commit_on_diff {
        lines.push("  git config user.email \"ci@cigen.dev\"".to_string());
        lines.push("  git config user.name \"CIGen\"".to_string());
        lines.push("  git add .circleci/config.yml".to_string());
        lines.push(
            "  git commit -m \"ci: update .circleci/config.yml from cigen\" || true".to_string(),
        );
        lines.push("  git push || true".to_string());
    }
    lines.extend([
        "  echo 'Detected config drift after regeneration'".to_string(),
        "  exit 1".to_string(),
        "fi".to_string(),
        String::new(),
    ]);
    let command = lines.join("\n");

    let mut run_map = Mapping::new();
    run_map.insert(
        Value::String("name".into()),
        Value::String("Self-check entrypoint".into()),
    );
    run_map.insert(Value::String("command".into()), Value::String(command));

    let mut wrapper = Mapping::new();
    wrapper.insert(Value::String("run".into()), Value::Mapping(run_map));
    Value::Mapping(wrapper)
}
