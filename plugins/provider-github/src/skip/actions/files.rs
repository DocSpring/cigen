//! The text of the two action files (`super`): `.github/cigen/skip-start/action.yml` and
//! `skip-end/action.yml`.
//!
//! The digest checks them exactly, so they're written as prettier writes them, with either quote
//! preference (`tests/skip_actions_format.rs`): no input has a quoted `default: ''`, which
//! prettier rewrites as `""` (or back), and an optional input left unset is empty anyway.

/// The file at `.github/cigen/skip-start/action.yml`, for jobs that install cigen `version`
/// (`None` when cigen is on `PATH` already). Its install step checks `install.sh`'s SHA-256
/// before it runs it, and fails the job when the script is missing or edited: the cigen it
/// installs computes the hash and decides the skip, and the job's hash covers the version the
/// step passes but never the script.
pub(crate) fn start_file(version: Option<&str>) -> String {
    let header = crate::scripts::header(
        "Starts a job's in-job skip: hashes its inputs, looks its pass up, says whether it runs.",
    );
    let body = format!(
        r#"name: cigen skip start
description: Hashes the job's inputs, looks its pass up in the Actions cache, and sets `run` to 'false' when it skips its steps.
inputs:
  job:
    description: The job's generated name, which keys its pass.
    required: true
  digest:
    description: The digest of cigen's skip actions when the workflow was generated.
    required: true
  hash-args:
    description: The job's `cigen hash` arguments, as shell words.
    required: true
  cigen-version:
    description: The cigen release to install first; empty when cigen is on PATH already.
    required: false
  matrix:
    description: The job's matrix entry, as JSON.
    required: false
outputs:
  run:
    description: "'false' when the job found its pass and skips its steps, else 'true'."
    value: ${{{{ steps.skip.outputs.run || 'true' }}}}
  job_hash:
    description: The job's hash.
    value: ${{{{ steps.compute_hash.outputs.job_hash }}}}
  hit:
    description: "'true' when its pass was found."
    value: ${{{{ steps.job_skip_cache.outputs.cache-hit }}}}
  hash-outputs:
    description: Every output of the hash step, as JSON (the releases modules install).
    value: ${{{{ toJSON(steps.compute_hash.outputs) }}}}
runs:
  using: composite
  steps:
    - name: Install cigen
      if: inputs.cigen-version != ''
      shell: sh
      env:
        CIGEN_VERSION: ${{{{ inputs.cigen-version }}}}
      run: |
{install_script}    - name: Compute source hash
      id: compute_hash
      shell: sh
      env:
        CIGEN_HASH_ARGS: ${{{{ inputs.hash-args }}}}
        CIGEN_DIGEST: ${{{{ inputs.digest }}}}
        CIGEN_MATRIX: ${{{{ inputs.matrix }}}}
      run: |
{hash_script}    - name: Restore skip cache
      id: job_skip_cache
      if: env.ACT != 'true'
      uses: {restore}
      with:
        path: {marker}
        key: {key}
    - name: Skip job (cached)
      id: skip
      if: steps.job_skip_cache.outputs.cache-hit == 'true' && github.event_name != 'schedule'
      shell: sh
      run: |
        echo 'Job cache hit; skipping remaining steps.'
        echo 'run=false' >> "$GITHUB_OUTPUT"
"#,
        install_script = indent(&install_script(version), 8),
        hash_script = indent(&hash_script(), 8),
        restore = cigen::actions::CACHE_RESTORE,
        marker = crate::state_paths::marker_dir("${{ inputs.job }}"),
        key = key("${{ steps.compute_hash.outputs.job_hash }}"),
    );
    crate::pin_comments::annotate(&format!("{header}{body}"))
}

/// The file at `.github/cigen/skip-end/action.yml`.
pub(crate) fn end_file() -> String {
    let header = crate::scripts::header(
        "Ends a job's in-job skip: records its pass, under the condition the job's step gives.",
    );
    let body = format!(
        r#"name: cigen skip end
description: Records the job's pass and saves it to the Actions cache.
inputs:
  job:
    description: The job's generated name, which keys its pass.
    required: true
  hash:
    description: The job's hash, from skip-start.
    required: true
  hit:
    description: "'true' when skip-start found its pass (the cache entry exists already)."
    required: false
  checked:
    description: "'true' to record only when the job's Rust toolchains and action refs are the ones its hash covered."
    required: false
runs:
  using: composite
  steps:
    - name: Record job completion
      id: cigen_record
      if: {events}
      shell: sh
      env:
        JOB_HASH: ${{{{ inputs.hash }}}}
        CIGEN_JOB: ${{{{ inputs.job }}}}
        CIGEN_CHECKED: ${{{{ inputs.checked }}}}
      run: |
{record}    - name: Save skip cache
      if: env.ACT != 'true' && inputs.hit != 'true' && steps.cigen_record.outputs.recorded == 'true'
      uses: {save}
      with:
        path: {marker}
        key: {key}
"#,
        events = cigen::github_events::recording_event(),
        record = indent(&record_script(), 8),
        save = cigen::actions::CACHE_SAVE,
        marker = crate::state_paths::marker_dir("${{ inputs.job }}"),
        key = key("${{ inputs.hash }}"),
    );
    crate::pin_comments::annotate(&format!("{header}{body}"))
}

/// The install step's script: the check of `install.sh` against the script cigen writes for
/// `version`, then the script. With no version, the step never runs (its `if:`), and runs the
/// script alone.
fn install_script(version: Option<&str>) -> String {
    let install = crate::install::INSTALL_SCRIPT;
    let run = format!("sh \"$GITHUB_WORKSPACE/{install}\" \"$CIGEN_VERSION\"\n");
    match version {
        Some(version) => format!(
            "{}{run}",
            crate::shared_files::check_command(
                &[&(
                    install.to_string(),
                    crate::install::install_script_file(version),
                )],
                true,
            )
        ),
        None => run,
    }
}

/// The pass marker's cache key for the hash expression `hash`, as the inline steps write it.
fn key(hash: &str) -> String {
    format!("job-skip-${{{{ runner.os }}}}-${{{{ runner.arch }}}}-${{{{ inputs.job }}}}-{hash}")
}

/// The hash step's script: `cigen hash` with the job's arguments. Each stated runner's value
/// is the `CIGEN_RUNS_ON_<index>` variable the `skip-start` step sets in its own `env:`, as the
/// inline hash step sets it: a composite action's steps get the calling step's variables, and a
/// value `toJSON` spreads over several lines (a runner array) reaches `cigen hash` whole. The arguments are cigen's own, written into the
/// workflow as shell words (they name `"$CIGEN_MATRIX"` and the runner variables, never a value),
/// so `eval` reads them as the inline step's script would.
fn hash_script() -> String {
    format!(
        r#"set -eu
cd "$GITHUB_WORKSPACE"
mkdir -p {state_dir}
eval "cigen hash $CIGEN_HASH_ARGS --skip-actions \"\$CIGEN_DIGEST\" --output job_hash --cache {file_hashes}"
"#,
        state_dir = crate::state_paths::STATE_DIR_SH,
        file_hashes = crate::state_paths::FILE_HASHES_SH.replace('"', "\\\""),
    )
}

/// The record step's script: checks the toolchains first when asked, records the marker, and
/// says it recorded, which the save needs.
fn record_script() -> String {
    format!(
        "if [ \"$CIGEN_CHECKED\" = true ] && ! {}; then\n  exit 0\nfi\n{}echo 'recorded=true' >> \"$GITHUB_OUTPUT\"\n",
        crate::hash_step::toolchains_checked(),
        crate::scripts::record_script("$CIGEN_JOB"),
    )
}

fn indent(text: &str, by: usize) -> String {
    let pad = " ".repeat(by);
    text.lines()
        .map(|line| {
            if line.is_empty() {
                "\n".to_string()
            } else {
                format!("{pad}{line}\n")
            }
        })
        .collect()
}
