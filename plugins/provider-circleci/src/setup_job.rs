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
    // The graph the plan reads from its file (`plan_graph.rs`), never from flags: a step's
    // command is one argument, which Linux caps at 128 KiB.
    let graph = crate::plan_graph::Graph::of(context, job_variants)?.arg()?;
    // Before the hashes, which take the contexts each job is given (#1119).
    let contexts = crate::pipeline_contexts::any(context);
    if contexts {
        steps.push(crate::pipeline_contexts::choose_step(context));
    }
    if !planned.is_empty() {
        steps.push(hash_jobs_step(&planned, context, &graph));
        // With a pass store, `cigen plan` looks them all up itself.
        if context.store.is_none() {
            for job in &planned {
                steps.extend(lookup_step(
                    job,
                    context.trust_branch_passes,
                    context.default_branch(),
                ));
            }
        }
    }
    let mut after = vec![graph.clone()];
    if contexts {
        after.push(crate::pipeline_contexts::plan_arg());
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
    if context.schema.commit_flags {
        let manual: Vec<String> = (context.triggers.iter())
            .filter(|(_, triggers)| triggers.manual)
            .map(|(workflow, _)| workflow.clone())
            .collect();
        // `cigen flags` reads the pipeline for a job with `triggers:`, and for one whose contexts
        // depend on it (#1119).
        let limited = (context.schema.jobs.iter())
            .any(|job| job.limited || !job.pipeline_contexts.is_empty());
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
            &every_job(context, &graph),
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
        steps.push(flag_steps::check_step(context.schema));
    }
    if let Some(on_fail) = &context.setup_options.on_fail {
        steps.extend(on_fail_steps(on_fail, context.scheduled_signal)?);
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
    graph: &str,
) -> Value {
    let config_flag = &context.config_flag;
    let args: Vec<String> = planned.iter().map(|job| plan_job_arg(job)).collect();
    let config_ids: Vec<&str> = planned.iter().map(|job| job.config_id.as_str()).collect();
    let (read, values) = pipeline_value_args(context, &config_ids);
    // A placed job hashes as its form, which the graph holds.
    let placements = match crate::placements::plan_args(context) {
        args if args.is_empty() => args,
        args => format!("{args}{graph}"),
    };
    let mut command = format!(
        "set -eu
{read}dir=\"${{MOCKCI_TMP:-/tmp}}/cigen/hashes\"
mkdir -p \"$dir\"
cigen plan --hash-dir \"$dir\" {}{values}{placements}{contexts}{config_flag} || echo \"cigen plan failed, so every job runs\"
",
        args.join(" "),
        contexts = match crate::pipeline_contexts::any(context) {
            true => crate::pipeline_contexts::plan_arg(),
            false => String::new(),
        },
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
fn every_job(context: &CircleciContext, graph: &str) -> String {
    let copy = "cp .circleci/main.yml .circleci/planned.yml";
    if !crate::placements::any(context) {
        return copy.to_string();
    }
    format!(
        "cigen plan --circleci-continue .circleci/main.yml --passed \"${{MOCKCI_TMP:-/tmp}}/cigen/none\"{}{} --output .circleci/planned.yml || {copy}",
        crate::placements::plan_args(context),
        // With placed jobs the graph holds their forms, so its file is written.
        graph,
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

/// The self-check (`setup_options.self_check`, #1050): `cigen generate --check --fast` compares every
/// file `cigen generate` writes (the setup config, the continued `main.yml`, `ungated.yml`, the
/// plan graph, another provider's files) with the commit's, prints a diff for each stale one, and
/// fails. It fails closed: any failure of the check, a config that no longer loads included, fails
/// the step. With `commit_on_diff` the step regenerates and commits every file first.
pub(crate) fn build_self_check_step(options: &SelfCheckOptions) -> Value {
    let mut lines = vec![
        "set -eu".to_string(),
        "if ! cigen generate --check --fast; then".to_string(),
    ];
    if options.commit_on_diff {
        // Only the files `generate` writes or removes are staged: a file a step left in the
        // checkout (a downloaded binary, a credential) is never committed. `--sparse` stages a
        // generated file outside a sparse checkout's paths, which `generate` wrote to the disk. The
        // paths go through a pipe, not a file: nothing in `/tmp` for another job to clobber. The
        // check exits 1 when a file is stale, which `-o pipefail` would stop on; when it can't
        // run, `jq` gets no JSON and stops the step.
        lines.extend(
            [
                "  stale=$({ cigen generate --check --fast --format json || true; } | jq -r '.stale[].path')",
                "  cigen generate",
                "  git config user.email \"ci@cigen.dev\"",
                "  git config user.name \"CIGen\"",
                "  printf '%s\\n' \"$stale\" | git add --sparse -A --pathspec-from-file=-",
                "  if git commit -m \"ci: regenerate the CI config with cigen\"; then",
                "    git show --name-status --format='tformat:Committed the regenerated files:' HEAD || true",
                "    git push || true",
                "  fi",
            ]
            .map(str::to_string),
        );
    }
    lines.extend([
        "  echo 'The generated CI config is out of date: run `cigen generate` and commit the result.'"
            .to_string(),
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

/// The project's `on_fail` steps, last, each `when: on_fail`. With `scheduled_only`, each first
/// checks the pipeline's scheduled signal and stops, passing, on any other pipeline.
fn on_fail_steps(
    on_fail: &crate::options::OnFailOptions,
    signal: crate::options::ScheduledSignal,
) -> Result<Vec<Value>> {
    let guard = if on_fail.scheduled_only {
        let Some((prelude, test)) = signal.test() else {
            anyhow::bail!(
                "`setup_options.on_fail.scheduled_only` needs a way to tell a scheduled pipeline apart, and `scheduled_pipeline_signal: none` gives none: remove `scheduled_only`, or name the signal your CircleCI defines"
            );
        };
        format!(
            "{prelude}if ! {test}; then\n  echo 'Not a scheduled pipeline: this step runs only when a scheduled pipeline fails.'\n  exit 0\nfi\n"
        )
    } else {
        String::new()
    };
    Ok((on_fail.steps.iter())
        .map(|run| {
            let mut run = run.clone();
            if let Some(Value::String(command)) = run.get("command") {
                let command = format!("{guard}{command}");
                run.insert("command".into(), command.into());
            }
            let mut step = Mapping::new();
            step.insert("run".into(), Value::Mapping(run));
            Value::Mapping(step)
        })
        .collect())
}
