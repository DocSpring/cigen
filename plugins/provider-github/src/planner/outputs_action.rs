//! The local composite action that gets one producer's outputs for a job that takes them
//! (`restore.rs`): `.github/cigen/outputs-get`, which `cigen generate` writes beside the shared
//! scripts. A job that reads the shared files carries one `uses:` step for each producer, in place
//! of the clear, download, restore and unpack steps it would inline: about 1,200 bytes a producer
//! in a workflow where a job takes several. A job in a container, which can't read the shared
//! files, inlines them.
//!
//! It runs the same steps under the same conditions as the inline ones. Inputs are always strings,
//! so every condition compares one with `'true'`: an input passed as `'false'`, or left out, never
//! counts. The unpack runs the shared `outputs-unpack.bash`, which the job's check of cigen's files
//! covers with this file (`shared_files::named`). Every `run:` step names `bash`, which Windows
//! runners have too.
use super::restore_scripts::{UNPACK_SCRIPT, clear};
use cigen::generated::SCRIPT_MARKER;

/// The action's directory, from the repository's root.
pub(crate) const DIR: &str = ".github/cigen/outputs-get";

/// The action's file, by path, with its contents.
pub(crate) fn files() -> (String, String) {
    (format!("{DIR}/action.yml"), file())
}

/// A pinned `uses:` value with its release tag, as the GitHub provider writes it.
fn pinned(uses: &str) -> String {
    match cigen::actions::tag_of(uses) {
        Some(tag) => format!("{uses} # {tag}"),
        None => uses.to_string(),
    }
}

/// `text`'s lines, indented for a `run: |` block of a composite step.
fn block(text: &str) -> String {
    text.lines()
        .map(|line| {
            if line.is_empty() {
                "\n".to_string()
            } else {
                format!("        {line}\n")
            }
        })
        .collect()
}

/// When the job restores the producer's pass record: it does (`restores`), and the plan skipped
/// the producer.
const RESTORES: &str = "inputs.restores == 'true' && inputs.skipped == 'true'";

/// The action's file.
fn file() -> String {
    format!(
        r#"{SCRIPT_MARKER}# Gets a producer's outputs for a job that takes them: its run artifact when it ran, or its pass record when the plan skipped it.
name: cigen outputs get
description: Gets a producer's outputs, from its run artifact when it ran or from the pass record the plan matched when it skipped, then unpacks them and checks every one.
inputs:
  job:
    description: The id of the job that takes the outputs, for its errors.
    required: true
  producer:
    description: The producer's job id.
    required: true
  outputs:
    description: The producer's outputs, one a line.
    required: true
  ran:
    description: true when the producer's job succeeded in this run, else false.
    required: true
  skipped:
    description: true when the plan skipped the producer, else false.
    required: true
  restores:
    description: true when this job restores the producer's pass record where the plan skipped it, else false.
    required: true
  hash:
    description: The producer's hash in the plan.
    required: false
  key:
    description: The pass record's key the plan matched.
    required: false
runs:
  using: composite
  steps:
    - name: Clear the producer's outputs
      shell: bash
      env:
        CIGEN_PRODUCER: ${{{{ inputs.producer }}}}
      run: |
{clear}    - name: Download the producer's outputs
      if: inputs.ran == 'true'
      continue-on-error: true
      uses: {download}
      with:
        name: cigen-outputs-${{{{ inputs.producer }}}}
        path: ${{{{ runner.temp }}}}/cigen-outputs
    - name: Restore the producer's outputs
      id: restore
      if: {RESTORES}
      uses: {restore}
      with:
        path: ~/.cache/cigen/outputs/${{{{ inputs.producer }}}}.tar
        key: ${{{{ inputs.key }}}}
    - name: Unpack the producer's outputs
      if: inputs.ran == 'true' || ({RESTORES})
      shell: bash
      env:
        CIGEN_JOB: ${{{{ inputs.job }}}}
        CIGEN_PRODUCER: ${{{{ inputs.producer }}}}
        CIGEN_OUTPUTS: ${{{{ inputs.outputs }}}}
        CIGEN_SKIPPED: ${{{{ inputs.skipped == 'true' && 'true' || '' }}}}
        CIGEN_HASH: ${{{{ inputs.hash }}}}
        CIGEN_KEY: ${{{{ inputs.key }}}}
        CIGEN_RESTORED: ${{{{ steps.restore.outputs.cache-matched-key }}}}
      run: bash "$GITHUB_WORKSPACE/{UNPACK_SCRIPT}"
"#,
        clear = block(clear()),
        download = pinned(cigen::actions::DOWNLOAD_ARTIFACT),
        restore = pinned(cigen::actions::CACHE_RESTORE),
    )
}

#[cfg(test)]
#[path = "outputs_action_tests.rs"]
mod tests;
