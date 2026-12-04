//! The setup job: installs cigen, hashes the planned jobs, looks up their passes and continues
//! with the main config minus the jobs that passed (`cigen plan`, `passes.rs`).
use crate::context::{CircleciContext, JobVariant};
use crate::install::install_step;
use crate::job::build_checkout_invocation;
use crate::options::{ScheduledSignal, SelfCheckOptions};
use crate::passes::{is_planned, lookup_step, plan_job_arg};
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
    let mut steps = vec![build_checkout_invocation(&context.checkout)];
    steps.push(install_step(&context.version));
    if let Some(self_check) = context
        .setup_options
        .self_check
        .as_ref()
        .filter(|cfg| cfg.enabled)
    {
        steps.push(build_self_check_step(self_check));
    }
    if !planned.is_empty() {
        steps.push(hash_jobs_step(&planned, &context.config_flag));
        steps.extend(planned.iter().map(|job| lookup_step(job)));
    }
    steps.push(plan_step(context.scheduled_signal));
    steps.push(build_continuation_step(&context.raw_config));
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
fn hash_jobs_step(planned: &[&cigen::plugin::protocol::JobDefinition], config_flag: &str) -> Value {
    let args: Vec<String> = planned.iter().map(|job| plan_job_arg(job)).collect();
    let mut command = format!(
        "set -eu
dir=\"${{TMPDIR:-/tmp}}/cigen/hashes\"
mkdir -p \"$dir\"
cigen plan --hash-dir \"$dir\" {}{config_flag} || echo \"cigen plan failed, so every job runs\"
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

/// Writes the config to continue with. `skip_cache`, a scheduled pipeline (which exists to catch
/// what changed outside the inputs, so it never skips) or a failed plan continues with every job.
fn plan_step(scheduled: ScheduledSignal) -> Value {
    let command = format!(
        r#"set -eu
if [ "<< pipeline.parameters.skip_cache >>" = "true" ]; then
  echo "skip_cache is set, so every job runs"
  cp .circleci/main.yml .circleci/planned.yml
elif {}; then
  echo "A scheduled pipeline, so every job runs"
  cp .circleci/main.yml .circleci/planned.yml
else
  cigen plan --circleci-continue .circleci/main.yml --passed "${{TMPDIR:-/tmp}}/cigen/passed" --hash-dir "${{TMPDIR:-/tmp}}/cigen/hashes" --output .circleci/planned.yml \
    || cp .circleci/main.yml .circleci/planned.yml
fi
"#,
        scheduled.test()
    );
    run_step("Plan jobs", &command, None)
}

pub(crate) fn build_self_check_step(options: &SelfCheckOptions) -> Value {
    let mut lines = vec![
        "set -euo pipefail".to_string(),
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

pub(crate) fn build_continuation_step(raw_config: &Value) -> Value {
    let mut params = Mapping::new();
    params.insert(
        Value::String("configuration_path".into()),
        Value::String(".circleci/planned.yml".into()),
    );

    let parameters = extract_parameters(raw_config);
    if !parameters.is_empty() {
        let mut json_parts = Vec::new();
        for (name, type_) in parameters {
            let val = if type_ == "string" || type_ == "enum" {
                format!("\"<< pipeline.parameters.{name} >>\"")
            } else {
                format!("<< pipeline.parameters.{name} >>")
            };
            json_parts.push(format!("\"{}\": {}", name, val));
        }
        let json_str = format!("{{ {} }}", json_parts.join(", "));
        params.insert(Value::String("parameters".into()), Value::String(json_str));
    }

    let mut wrapper = Mapping::new();
    wrapper.insert(
        Value::String("continuation/continue".into()),
        Value::Mapping(params),
    );
    Value::Mapping(wrapper)
}

pub(crate) fn extract_parameters(raw: &Value) -> Vec<(String, String)> {
    raw.as_mapping()
        .and_then(|map| map.get(&Value::String("parameters".into())))
        .and_then(Value::as_mapping)
        .map(|mapping| {
            mapping
                .iter()
                .filter_map(|(k, v)| {
                    let name = k.as_str()?.to_string();
                    let type_ = v
                        .as_mapping()
                        .and_then(|m| m.get(&Value::String("type".into())))
                        .and_then(|t| t.as_str())
                        .unwrap_or("string")
                        .to_string();
                    Some((name, type_))
                })
                .collect()
        })
        .unwrap_or_default()
}
