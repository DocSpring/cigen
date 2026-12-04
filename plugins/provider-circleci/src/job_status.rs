//! Job-status markers: the hash, restore, record and save steps that let a job be skipped.
use crate::context::JobVariant;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// The `cigen hash` command for a job, with the digest of the module expansions it was
/// generated with, so the hash covers the steps this config runs. It names the job's config id
/// (`build/test`), which is all `cigen hash` knows, not the name it's generated as.
fn cigen_hash_command(job: &JobDefinition, config_flag: &str) -> String {
    let mut command = format!("cigen hash --job {}{config_flag}", job.config_id);
    if !job.modules_digest.is_empty() {
        command.push_str(&format!(" --modules-digest {}", job.modules_digest));
    }
    command
}

pub(crate) fn build_job_hash_step(variant: &JobVariant, config_flag: &str) -> Value {
    let command = [
        "set -euo pipefail".to_string(),
        "mkdir -p /tmp/cigen".to_string(),
        format!(
            "JOB_HASH=$({} | tr -d '\\r')",
            cigen_hash_command(variant.job, config_flag)
        ),
        "printf '%s' \"$JOB_HASH\" > /tmp/cigen/job_hash".to_string(),
        "echo \"export JOB_HASH=$JOB_HASH\" >> $BASH_ENV".to_string(),
        format!(
            "echo 'Computed hash for {}: '$JOB_HASH",
            variant.variant_name
        ),
        String::new(),
    ]
    .join("\n");

    let mut run_map = Mapping::new();
    run_map.insert(
        Value::String("name".into()),
        Value::String(format!("Hash sources for {}", variant.variant_name)),
    );
    run_map.insert(Value::String("command".into()), Value::String(command));

    let mut wrapper = Mapping::new();
    wrapper.insert(Value::String("run".into()), Value::Mapping(run_map));
    Value::Mapping(wrapper)
}

pub(crate) fn build_job_status_restore_step(variant: &JobVariant) -> Value {
    let mut restore_map = Mapping::new();
    restore_map.insert(
        Value::String("name".into()),
        Value::String(format!("Restore job status: {}", variant.variant_name)),
    );
    restore_map.insert(
        Value::String("keys".into()),
        Value::Sequence(vec![
            Value::String(job_status_cache_key(&variant.variant_name)),
            Value::String("linux-{{ checksum \"/etc/os-release\" }}-job_status-exists-v1-".into()),
        ]),
    );

    let mut wrapper = Mapping::new();
    wrapper.insert(
        Value::String("restore_cache".into()),
        Value::Mapping(restore_map),
    );
    Value::Mapping(wrapper)
}

pub(crate) fn job_status_cache_key(job_name: &str) -> String {
    format!(
        "linux-{{{{ checksum \"/etc/os-release\" }}}}-job_status-exists-v1-{job_name}-{{{{ checksum \"/tmp/cigen/job_hash\" }}}}"
    )
}

pub(crate) fn build_job_runtime_hash_step(job: &JobDefinition, config_flag: &str) -> Value {
    let command = [
        "set -euo pipefail".to_string(),
        "mkdir -p /tmp/cigen /tmp/cigen_job_exists".to_string(),
        format!(
            "JOB_HASH=$({} | tr -d '\\r')",
            cigen_hash_command(job, config_flag)
        ),
        "printf '%s' \"$JOB_HASH\" > /tmp/cigen/job_hash".to_string(),
        "echo \"export JOB_HASH=$JOB_HASH\" >> $BASH_ENV".to_string(),
        "echo \"Computed job hash: $JOB_HASH\"".to_string(),
        String::new(),
    ]
    .join("\n");

    let mut run_map = Mapping::new();
    run_map.insert(
        Value::String("name".into()),
        Value::String("Compute job hash".into()),
    );
    run_map.insert(Value::String("command".into()), Value::String(command));

    let mut wrapper = Mapping::new();
    wrapper.insert(Value::String("run".into()), Value::Mapping(run_map));
    Value::Mapping(wrapper)
}

pub(crate) fn build_job_completion_marker_step(job: &JobDefinition, config_flag: &str) -> Value {
    let command = [
        "set -euo pipefail".to_string(),
        "mkdir -p /tmp/cigen_job_exists".to_string(),
        "if [ -z \"${JOB_HASH:-}\" ]; then".to_string(),
        format!(
            "  JOB_HASH=$({} | tr -d '\\r')",
            cigen_hash_command(job, config_flag)
        ),
        "fi".to_string(),
        "printf '%s' \"$JOB_HASH\" > /tmp/cigen/job_hash".to_string(),
        "touch \"/tmp/cigen_job_exists/done_${JOB_HASH}\"".to_string(),
        "echo \"Recorded job completion for $JOB_HASH\"".to_string(),
        String::new(),
    ]
    .join("\n");

    let mut run_map = Mapping::new();
    run_map.insert(
        Value::String("name".into()),
        Value::String("Record job completion".into()),
    );
    run_map.insert(Value::String("command".into()), Value::String(command));
    run_map.insert(
        Value::String("when".into()),
        Value::String("on_success".into()),
    );

    let mut wrapper = Mapping::new();
    wrapper.insert(Value::String("run".into()), Value::Mapping(run_map));
    Value::Mapping(wrapper)
}

pub(crate) fn build_job_status_save_step(job: &JobDefinition) -> Value {
    let mut save_map = Mapping::new();
    save_map.insert(
        Value::String("name".into()),
        Value::String("Persist job status".into()),
    );
    save_map.insert(
        Value::String("key".into()),
        Value::String(job_status_cache_key(&job.id)),
    );
    save_map.insert(
        Value::String("paths".into()),
        Value::Sequence(vec![Value::String("/tmp/cigen_job_exists".into())]),
    );
    save_map.insert(
        Value::String("when".into()),
        Value::String("on_success".into()),
    );

    let mut wrapper = Mapping::new();
    wrapper.insert(Value::String("save_cache".into()), Value::Mapping(save_map));
    Value::Mapping(wrapper)
}

pub(crate) fn build_skip_list_append_step(variant: &JobVariant, workflow_id: &str) -> Value {
    let skip_file = format!("/tmp/skip/{}.txt", workflow_id);
    let command = [
        "set -euo pipefail".to_string(),
        format!(
            "if [ -f '/tmp/cigen_job_exists/done_${{JOB_HASH}}' ]; then echo '{}' >> {}; fi",
            variant.variant_name, skip_file
        ),
        "rm -rf /tmp/cigen_job_exists".to_string(),
        String::new(),
    ]
    .join("\n");

    let mut run_map = Mapping::new();
    run_map.insert(
        Value::String("name".into()),
        Value::String(format!("Probe exists: {}", variant.variant_name)),
    );
    run_map.insert(Value::String("command".into()), Value::String(command));

    let mut wrapper = Mapping::new();
    wrapper.insert(Value::String("run".into()), Value::Mapping(run_map));
    Value::Mapping(wrapper)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_steps_pass_the_config_only_when_cigen_cannot_find_it() {
        // A job in a subdirectory: generated as `test`, hashed by its config id.
        let job = JobDefinition {
            id: "test".into(),
            config_id: "build/test".into(),
            ..Default::default()
        };
        let command = |step: Value| serde_yaml::to_string(&step).unwrap();
        let default = command(build_job_runtime_hash_step(&job, ""));
        assert!(
            default.contains("cigen hash --job build/test | tr"),
            "{default}"
        );
        let named = command(build_job_completion_marker_step(&job, " --config ci.yml"));
        assert!(
            named.contains("cigen hash --job build/test --config ci.yml | tr"),
            "{named}"
        );
    }
}
