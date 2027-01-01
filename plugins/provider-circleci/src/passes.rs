//! Pass records: how a job that passed is skipped next time on CircleCI.
//!
//! - The setup job runs `cigen plan --hash-dir` to write each planned job's hash to
//!   `/tmp/cigen/hashes/<job>`, then looks up
//!   `cigen-pass-v2-<job>-{{ checksum <hash file> }}-branch:<branch>:` with `restore_cache`, for
//!   its own branch and then `main`, which restores `/tmp/cigen/passed/<job>` if the job passed
//!   with that hash there. `cigen plan --circleci-continue` leaves those jobs out of the config it continues with.
//! - A planned job hashes its inputs before its own steps, and after they all succeed copies
//!   its hash to `/tmp/cigen/passed/<job>` and saves it under the same key. A job with
//!   `parallelism` leaves that to its recorder job, which runs after every container succeeded
//!   (`recorder.rs`). `cigen plan` counts
//!   a pass only if that file holds the hash the setup job computed. A fork build stops first, so it
//!   never records.
//!
//! restore_cache matches keys as prefixes. The checksum is 44 base64 characters with no `-`, so
//! one job's key never starts another's, and `branch:<name>:` ends it exactly. Paths are under `/tmp`, because
//! a cache restores to the absolute path it was saved from and every image has `/tmp`; steps
//! write through `${MOCKCI_TMP:-/tmp}`, never `$TMPDIR`: a cache, workspace or `checksum` path
//! names the literal `/tmp`, and a macOS executor (or a job's `environment:`) moves `TMPDIR`
//! elsewhere (#422). Only mockci sets `MOCKCI_TMP`, to the job's own `/tmp`.
use crate::context::CircleciContext;
use crate::yaml::{parse_yaml_value, run_step, single};
use anyhow::{Result, bail};
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// Whether `job` takes part: the core gives it a skip flow (`cigen::skip_flow`: it has inputs,
/// and isn't the install job; each instance of a cigen `matrix:` job hashes with its entry), and
/// the pipeline-value scanner can vouch for it (`pipeline_values.rs`: no `pipeline.number`, no
/// unlisted orb step, and no job it needs that always runs). The setup job looks its pass up,
/// and `cigen plan` can leave it out.
pub(crate) fn is_planned(job: &JobDefinition, context: &CircleciContext) -> bool {
    job.skip_flow && !context.pipeline.always_runs.contains(&job.id)
}

/// The pipeline values hashing `config_ids` mixes in: shell lines reading each value from a
/// quoted heredoc, and the `--pipeline-value` and `--uses-pipeline-value` arguments, the same
/// for `cigen hash` in a job and `cigen plan` in the setup job.
pub(crate) fn pipeline_value_args(
    context: &CircleciContext,
    config_ids: &[&str],
) -> (String, String) {
    let pairs = context.pipeline.hashed(config_ids);
    let names: std::collections::BTreeSet<&str> =
        pairs.iter().map(|(_, name)| name.as_str()).collect();
    let mut read = String::new();
    let mut args = String::new();
    for (index, name) in names.iter().enumerate() {
        let variable = format!("pv{index}");
        read.push_str(&crate::heredoc::read_value(&variable, name));
        args.push_str(&format!(" --pipeline-value \"{name}=${variable}\""));
    }
    for (job, name) in &pairs {
        args.push_str(&format!(
            " --uses-pipeline-value {}",
            shell_quote(&format!("{job}={name}"))
        ));
    }
    (read, args)
}

/// Whether a planned job records its own pass, after its steps. A job with `parallelism` can't:
/// one container could pass while another fails. Its recorder job does (`recorder.rs`). With a
/// pass store, every planned job hands its hash to the gate, which records it once every
/// container passed (`store.rs`).
pub(crate) fn records_itself(job: &JobDefinition, context: &CircleciContext) -> Result<bool> {
    Ok(is_planned(job, context) && (context.store.is_some() || parallelism(job)? <= 1))
}

/// How many containers run `job`: its `parallelism`, which must be a whole number from 1. cigen
/// needs the number to record the job's pass (`recorder.rs`) and to check every container in
/// `cigen_gate`; read as one container, a value it can't parse would let each container record
/// its own pass and the gate count one marker. CircleCI would accept a parameter such as
/// `<< parameters.n >>`, so that's refused with the fix.
pub(crate) fn parallelism(job: &JobDefinition) -> Result<u64> {
    let Some(raw) = job.extra.get("parallelism") else {
        return Ok(1);
    };
    match parse_yaml_value(raw) {
        Ok(Value::Number(n)) if n.as_u64().is_some_and(|n| n >= 1) => Ok(n.as_u64().unwrap_or(1)),
        _ => bail!(
            "Job `{}`: `parallelism` must be a whole number from 1, found `{}`. cigen needs the number to record the job's pass once every container has passed, and to check each container in cigen_gate, so a parameter or a quoted string can't be used: write the number.",
            job.id,
            raw.trim()
        ),
    }
}

/// The key a pass of `job` on `branch` is saved under (`branch` is a template such as
/// `{{ .Branch }}`, or a name). Git branch names can't contain `:`, so `branch:<name>:` ends the
/// key exactly: no other branch's key starts with it.
pub(crate) fn pass_key(job: &str, branch: &str) -> String {
    format!("cigen-pass-v2-{job}-{{{{ checksum \"/tmp/cigen/hashes/{job}\" }}}}-branch:{branch}:")
}

/// `cigen hash --job <config id>` as the job runs it, with its modules digest and, for one
/// instance of a cigen `matrix:` job, its entry, so each instance has its own hash. A job in a
/// subdirectory runs as `test` but is `build/test` in the config, which is all `cigen hash` knows.
fn hash_command(job: &JobDefinition, config_flag: &str, values: &str) -> String {
    let mut command = format!(
        "cigen hash --job {}{config_flag}{values}",
        shell_word(&literal(&job.config_id))
    );
    if !job.modules_digest.is_empty() {
        command.push_str(&format!(" --modules-digest {}", job.modules_digest));
    }
    // What the job was generated from, so a stale config runs it (#671).
    if !job.definition_digest.is_empty() {
        command.push_str(&format!(
            " --definition-digest {}",
            shell_word(&job.definition_digest)
        ));
    }
    if !job.matrix_entry.is_empty() {
        command.push_str(&format!(
            " --matrix {}",
            shell_quote(&literal(&job.matrix_entry))
        ));
    }
    // A placed form hashes as its job under the placement, with a hash of its own (#863).
    if !job.placement.is_empty() {
        command.push_str(&format!(" --placement {}", shell_word(&job.placement)));
    }
    if !job.modules_digest.is_empty() {
        command.push_str(&format!(" --toolchains \"{}\"", toolchains_file(job)));
    }
    // The contexts the plan chose, from the job's environment (#1119): the command fails when
    // they're missing, so a job the plan didn't fill in never records a pass.
    if !job.hashed_context_jobs.is_empty() {
        command.push_str(" --pipeline-contexts-env");
    }
    // Its command inputs with `name:` reach its later steps through `$BASH_ENV`.
    if job.command_env {
        command.push_str(" --export-env bash");
    }
    command
}

/// Where a job with modules writes its Rust channels and the manifests it hashed
/// (`cigen hash --toolchains`), for `cigen check-toolchains` before it records.
pub(crate) fn toolchains_file(job: &JobDefinition) -> String {
    format!("${{MOCKCI_TMP:-/tmp}}/cigen/toolchains/{}.json", job.id)
}

/// `value` with each `<<` escaped as `\<<`, which CircleCI turns back into `<<` when it compiles
/// the config, so a matrix value holding a pipeline tag (`<< pipeline.git.branch >>`) or a bare
/// `<<` reaches `cigen hash` as written, not filled in.
pub(crate) fn literal(value: &str) -> String {
    value.replace("<<", "\\<<")
}

/// `value` as one single-quoted shell word.
pub(crate) fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// `value` as one shell word: as it is when it holds nothing a shell reads specially, as most
/// job ids do, otherwise single-quoted (a job id with a space, `x y`).
pub(crate) fn shell_word(value: &str) -> String {
    let plain = !value.is_empty()
        && value.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | ':' | '=' | '@')
        });
    if plain {
        value.to_string()
    } else {
        shell_quote(value)
    }
}

/// `--job <name>[:<config id>][=<digest>][@<definition>]` for `cigen plan`, matching
/// `hash_command`: it hashes
/// the config id and writes the hash under the name the job runs as, as the job's own step does.
pub(crate) fn plan_job_arg(job: &JobDefinition) -> String {
    let mut spec = job.id.clone();
    if job.config_id != job.id {
        spec.push_str(&format!(":{}", job.config_id));
    }
    if !job.modules_digest.is_empty() {
        spec.push_str(&format!("={}", job.modules_digest));
    }
    if !job.definition_digest.is_empty() {
        spec.push_str(&format!("@{}", job.definition_digest));
    }
    let mut arg = format!("--job {}", shell_word(&literal(&spec)));
    if !job.matrix_entry.is_empty() {
        let entry = format!("{}={}", job.id, job.matrix_entry);
        arg.push_str(&format!(" --matrix {}", shell_quote(&literal(&entry))));
    }
    arg
}

/// Before the job's own steps: its hash, from the files as checked out, written with no
/// newline, as `cigen plan --hash-dir` writes the setup job's copy, so both have one checksum.
pub(crate) fn hash_step(job: &JobDefinition, context: &CircleciContext) -> Value {
    let id = &job.id;
    let (read, values) = pipeline_value_args(context, &[job.config_id.as_str()]);
    let command = format!(
        "set -eu\n{read}mkdir -p \"${{MOCKCI_TMP:-/tmp}}/cigen/hashes\"\nhash=$({})\nprintf '%s' \"$hash\" > \"${{MOCKCI_TMP:-/tmp}}/cigen/hashes/{id}\"\necho \"Hash: $hash\"\n",
        hash_command(job, &context.config_flag, &values)
    );
    run_step("Hash inputs", &command, None)
}

/// Which Rust toolchains a job checks before it records (`cigen check-toolchains`).
pub(crate) enum ToolchainCheck {
    /// A job without modules hashes none.
    None,
    /// A job with modules that records itself checks the toolchains it installed.
    Own,
    /// A recorder checks the toolchains each of its job's containers installed, from the
    /// workspace (`toolchains.rs`); a container that left none fails the check.
    Containers(u64),
}

/// After every step succeeded: the pass record, unless this is a fork build or, in a config with
/// `tags` (`tags`), a tag pipeline (`tag_pipelines.rs`). A job with
/// modules records only when the Rust toolchains it installed are the ones its hash covered;
/// otherwise it halts with its result kept, records nothing, and runs again next time.
pub(crate) fn record_steps(
    job: &JobDefinition,
    check: ToolchainCheck,
    store: Option<&crate::context::Store>,
    tags: bool,
) -> Vec<Value> {
    let file = toolchains_file(job);
    let hash = format!(
        "--hash \"$(cat \"${{MOCKCI_TMP:-/tmp}}/cigen/hashes/{}\")\"",
        job.id
    );
    let halt = "  circleci step halt\n  exit 0\n";
    let check = match check {
        ToolchainCheck::None => String::new(),
        ToolchainCheck::Own => {
            format!("if ! cigen check-toolchains \"{file}\" {hash}; then\n{halt}fi\n")
        }
        ToolchainCheck::Containers(containers) => {
            let nodes: Vec<String> = (0..containers).map(|node| node.to_string()).collect();
            format!(
                "for node in {}; do\n  if ! RUSTUP_HOME=\"{}/$node\" cigen check-toolchains \"{file}\" {hash}; then\n    circleci step halt\n    exit 0\n  fi\ndone\n",
                nodes.join(" "),
                crate::toolchains::CONTAINERS_DIR.replace("{job}", &job.id),
            )
        }
    };
    let tag = if tags {
        crate::tag_pipelines::stop_recording(true)
    } else {
        String::new()
    };
    let checks = format!(
        "set -eu\n{tag}if [ -n \"${{CIRCLE_PR_REPONAME:-}}\" ] || [ -n \"${{CIRCLE_PR_USERNAME:-}}\" ]; then\n  echo \"A fork build records no pass.\"\n  circleci step halt\n  exit 0\nfi\n{check}"
    );
    if store.is_some() {
        let (write, persist) = crate::store::pass_steps(job);
        let mut steps = vec![run_step("Mark pass", &format!("{checks}{write}"), None)];
        steps.extend(persist);
        return steps;
    }
    let command = format!(
        "{checks}mkdir -p \"${{MOCKCI_TMP:-/tmp}}/cigen/passed\"\ncp \"${{MOCKCI_TMP:-/tmp}}/cigen/hashes/{0}\" \"${{MOCKCI_TMP:-/tmp}}/cigen/passed/{0}\"\n",
        job.id
    );
    let mut save = Mapping::new();
    save.insert("name".into(), "Record pass".into());
    save.insert("key".into(), pass_key(&job.id, "{{ .Branch }}").into());
    save.insert(
        "paths".into(),
        Value::Sequence(vec![format!("/tmp/cigen/passed/{}", job.id).into()]),
    );
    vec![
        run_step("Mark pass", &command, None),
        single("save_cache", Value::Mapping(save)),
    ]
}

/// In the setup job: restores the job's pass marker if it passed with this hash on this
/// branch or on the default branch. A pass on another branch never counts: a job can behave
/// differently there (`$CIRCLE_BRANCH`, `<< pipeline.git.branch >>`, a context only `main` may
/// use), so its pass says nothing about this branch.
///
/// With `trust_branch_passes` (#1075), a pipeline on the default branch also restores a pass
/// recorded on any branch for the same hash: every key that starts `branch:`. The project has
/// said every branch's code is trusted with the default branch's skips.
///
/// `default_branch` is the branch whose passes every branch may reuse, as on GitHub, where a
/// branch's cache can read the default branch's.
pub(crate) fn lookup_step(
    job: &JobDefinition,
    trust_branch_passes: bool,
    default_branch: &str,
) -> Vec<Value> {
    let mut restore = Mapping::new();
    restore.insert("name".into(), format!("Look up pass: {}", job.id).into());
    restore.insert(
        "keys".into(),
        Value::Sequence(vec![
            pass_key(&job.id, "{{ .Branch }}").into(),
            pass_key(&job.id, default_branch).into(),
        ]),
    );
    let mut steps = vec![single("restore_cache", Value::Mapping(restore))];
    if trust_branch_passes {
        let mut any = Mapping::new();
        any.insert(
            "name".into(),
            format!("Look up pass on any branch: {}", job.id).into(),
        );
        let key = pass_key(&job.id, "");
        let prefix = key.strip_suffix(':').unwrap_or(&key);
        any.insert("keys".into(), Value::Sequence(vec![prefix.into()]));
        let mut when = Mapping::new();
        let mut equal = Mapping::new();
        equal.insert(
            "equal".into(),
            Value::Sequence(vec![
                default_branch.into(),
                "<< pipeline.git.branch >>".into(),
            ]),
        );
        when.insert("condition".into(), Value::Mapping(equal));
        when.insert(
            "steps".into(),
            Value::Sequence(vec![single("restore_cache", Value::Mapping(any))]),
        );
        steps.push(single("when", Value::Mapping(when)));
    }
    steps
}
