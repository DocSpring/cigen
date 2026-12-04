//! The setup job: compiles or checks cigen, hashes jobs, and continues with the jobs that must run.
use crate::context::{CircleciContext, JobVariant};
use crate::job::build_checkout_invocation;
use crate::job_status::{
    build_job_hash_step, build_job_status_restore_step, build_skip_list_append_step,
};
use crate::options::{SelfCheckOptions, SetupOptions};
use anyhow::Result;
use serde_yaml::{Mapping, Value};

pub(crate) fn build_setup_job(
    context: &CircleciContext,
    workflow_id: &str,
    job_variants: &[JobVariant],
) -> Result<Value> {
    let mut job = Mapping::new();

    let image = context
        .setup_options
        .image
        .clone()
        .unwrap_or_else(|| "cimg/rust:1.76".to_string());

    let mut docker_entries = Vec::new();
    let mut docker_map = Mapping::new();
    docker_map.insert(Value::String("image".into()), Value::String(image));
    docker_entries.push(Value::Mapping(docker_map));
    job.insert(
        Value::String("docker".into()),
        Value::Sequence(docker_entries),
    );

    if let Some(resource_class) = &context.setup_options.resource_class {
        job.insert(
            Value::String("resource_class".into()),
            Value::String(resource_class.clone()),
        );
    }

    let mut steps = Vec::new();
    steps.push(build_checkout_invocation(&context.checkout));

    if context.setup_options.compile_cigen {
        steps.push(build_compile_cigen_step(&context.setup_options));
    }

    if let Some(self_check) = context
        .setup_options
        .self_check
        .as_ref()
        .filter(|cfg| cfg.enabled)
    {
        steps.push(build_self_check_step(self_check));
    }

    steps.push(build_skip_cache_parameter_step());
    steps.push(build_prepare_skip_list_step());

    for variant in job_variants {
        if variant.job.source_files.is_empty() {
            continue;
        }
        steps.push(build_job_hash_step(variant, &context.config_flag));
        steps.push(build_job_status_restore_step(variant));
        steps.push(build_skip_list_append_step(variant, workflow_id));
    }

    steps.push(build_generate_main_step(workflow_id));
    steps.push(build_continuation_step(&context.raw_config));

    job.insert(Value::String("steps".into()), Value::Sequence(steps));

    Ok(Value::Mapping(job))
}

pub(crate) fn build_compile_cigen_step(options: &SetupOptions) -> Value {
    let mut lines = Vec::new();
    lines.push("set -euo pipefail".to_string());

    if let Some(repo) = &options.compile_repository {
        let path = options
            .compile_path
            .clone()
            .unwrap_or_else(|| "/tmp/cigen".to_string());
        lines.push(format!("rm -rf {path}"));
        lines.push(format!("git clone {repo} {path}"));
        lines.push(format!("cd {path}"));
        if let Some(rev) = &options.compile_ref {
            lines.push(format!("git checkout {rev}"));
        }
        lines.push("cargo build --release".to_string());
        lines.push(format!(
            "echo \"export PATH=\\\"{path}/target/release:$PATH\\\"\" >> $BASH_ENV"
        ));
    } else {
        lines.push("cargo build --release".to_string());
        lines.push(
            "echo \"export PATH=\\\"$(pwd)/target/release:$PATH\\\"\" >> $BASH_ENV".to_string(),
        );
    }

    lines.push(String::new());
    let command = lines.join("\n");

    let mut run_map = Mapping::new();
    run_map.insert(
        Value::String("name".into()),
        Value::String("Compile cigen".into()),
    );
    run_map.insert(Value::String("command".into()), Value::String(command));

    let mut wrapper = Mapping::new();
    wrapper.insert(Value::String("run".into()), Value::Mapping(run_map));
    Value::Mapping(wrapper)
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

pub(crate) fn build_skip_cache_parameter_step() -> Value {
    let command = [
        "set -euo pipefail".to_string(),
        "if [ \"<< pipeline.parameters.skip_cache >>\" = \"true\" ]; then".to_string(),
        "  cigen generate main".to_string(),
        "  circleci step halt".to_string(),
        "fi".to_string(),
        String::new(),
    ]
    .join("\n");

    let mut run_map = Mapping::new();
    run_map.insert(
        Value::String("name".into()),
        Value::String("Handle skip_cache parameter".into()),
    );
    run_map.insert(Value::String("command".into()), Value::String(command));

    let mut wrapper = Mapping::new();
    wrapper.insert(Value::String("run".into()), Value::Mapping(run_map));
    Value::Mapping(wrapper)
}

pub(crate) fn build_prepare_skip_list_step() -> Value {
    let command =
        "rm -rf /tmp/skip && mkdir -p /tmp/skip /tmp/cigen /tmp/cigen_job_exists\n".to_string();

    let mut run_map = Mapping::new();
    run_map.insert(
        Value::String("name".into()),
        Value::String("Prepare skip list".into()),
    );
    run_map.insert(Value::String("command".into()), Value::String(command));

    let mut wrapper = Mapping::new();
    wrapper.insert(Value::String("run".into()), Value::Mapping(run_map));
    Value::Mapping(wrapper)
}

pub(crate) fn build_generate_main_step(workflow_id: &str) -> Value {
    let skip_file = format!("/tmp/skip/{}.txt", workflow_id);
    let command = format!(
        "set -euo pipefail\nif [ -s \"{skip}\" ]; then\n  CIGEN_SKIP_JOBS_FILE=\"{skip}\" cigen generate main\nelse\n  cigen generate main\nfi\n",
        skip = skip_file
    );

    let mut run_map = Mapping::new();
    run_map.insert(
        Value::String("name".into()),
        Value::String("Generate filtered main".into()),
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
        Value::String(".circleci/main.yml".into()),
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
