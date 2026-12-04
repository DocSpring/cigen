//! Pass records: how a job that passed is skipped next time on CircleCI.
//!
//! - The setup job runs `cigen plan --hash-dir` to write each planned job's hash to
//!   `/tmp/cigen/hashes/<job>`, then looks up `cigen-pass-v1-<job>-{{ checksum <hash file> }}`
//!   with `restore_cache`, which restores `/tmp/cigen/passed/<job>` if the job passed with that
//!   hash. `cigen plan --circleci-continue` leaves those jobs out of the config it continues with.
//! - A planned job hashes its inputs before its own steps, and after they all succeed copies
//!   its hash to `/tmp/cigen/passed/<job>` and saves it under the same key. `cigen plan` counts
//!   a pass only if that file holds the hash the setup job computed. A fork build stops first, so it
//!   never records.
//!
//! restore_cache matches keys as prefixes. The key ends with the checksum, 44 base64 characters
//! with no `-`, so one job's key is never a prefix of another's. Paths are under `/tmp`, because
//! a cache restores to the absolute path it was saved from and every image has `/tmp`; steps
//! write through `${TMPDIR:-/tmp}`, which is `/tmp` on CircleCI.
use crate::yaml::{run_step, single};
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// Whether `job` takes part: it has inputs to hash, and it runs in one container. A job with
/// `parallelism` never records, since one container could pass while another fails.
pub(crate) fn is_planned(job: &JobDefinition) -> bool {
    !job.source_files.is_empty() && parallelism(job) <= 1
}

pub(crate) fn parallelism(job: &JobDefinition) -> u64 {
    job.extra
        .get("parallelism")
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(1)
}

fn pass_key(job: &str) -> String {
    format!("cigen-pass-v1-{job}-{{{{ checksum \"/tmp/cigen/hashes/{job}\" }}}}")
}

/// `cigen hash --job <id>` as the job runs it, with its modules digest.
fn hash_command(job: &JobDefinition, config_flag: &str) -> String {
    let mut command = format!("cigen hash --job {}{config_flag}", job.id);
    if !job.modules_digest.is_empty() {
        command.push_str(&format!(" --modules-digest {}", job.modules_digest));
    }
    command
}

/// `--job <id>[=<digest>]` for `cigen plan`, matching `hash_command`.
pub(crate) fn plan_job_arg(job: &JobDefinition) -> String {
    if job.modules_digest.is_empty() {
        format!("--job {}", job.id)
    } else {
        format!("--job {}={}", job.id, job.modules_digest)
    }
}

/// Before the job's own steps: its hash, from the files as checked out, written with no
/// newline, as `cigen plan --hash-dir` writes the setup job's copy, so both have one checksum.
pub(crate) fn hash_step(job: &JobDefinition, config_flag: &str) -> Value {
    let id = &job.id;
    let command = format!(
        "set -eu\nmkdir -p \"${{TMPDIR:-/tmp}}/cigen/hashes\"\nhash=$({})\nprintf '%s' \"$hash\" > \"${{TMPDIR:-/tmp}}/cigen/hashes/{id}\"\necho \"Hash: $hash\"\n",
        hash_command(job, config_flag)
    );
    run_step("Hash inputs", &command, None)
}

/// After every step succeeded: the pass record, unless this is a fork build.
pub(crate) fn record_steps(job: &JobDefinition) -> Vec<Value> {
    let command = format!(
        "set -eu\nif [ -n \"${{CIRCLE_PR_REPONAME:-}}\" ] || [ -n \"${{CIRCLE_PR_USERNAME:-}}\" ]; then\n  echo \"A fork build records no pass.\"\n  circleci step halt\n  exit 0\nfi\nmkdir -p \"${{TMPDIR:-/tmp}}/cigen/passed\"\ncp \"${{TMPDIR:-/tmp}}/cigen/hashes/{0}\" \"${{TMPDIR:-/tmp}}/cigen/passed/{0}\"\n",
        job.id
    );
    let mut save = Mapping::new();
    save.insert("name".into(), "Record pass".into());
    save.insert("key".into(), pass_key(&job.id).into());
    save.insert(
        "paths".into(),
        Value::Sequence(vec![format!("/tmp/cigen/passed/{}", job.id).into()]),
    );
    vec![
        run_step("Mark pass", &command, None),
        single("save_cache", Value::Mapping(save)),
    ]
}

/// In the setup job: restores the job's pass marker if it passed with this hash.
pub(crate) fn lookup_step(job: &JobDefinition) -> Value {
    let mut restore = Mapping::new();
    restore.insert("name".into(), format!("Look up pass: {}", job.id).into());
    restore.insert(
        "keys".into(),
        Value::Sequence(vec![pass_key(&job.id).into()]),
    );
    single("restore_cache", Value::Mapping(restore))
}
