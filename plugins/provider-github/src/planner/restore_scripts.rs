//! The bash scripts of `restore.rs`, from the shared templates in `cigen::outputs`: a producer
//! packs its outputs into a tar, and a job that takes them unpacks it and checks every output.
//! Both run on Linux runners only (`restore.rs`).

use std::sync::LazyLock;

/// GitHub's side of the shared scripts (`cigen::outputs`): errors as workflow annotations, the
/// cache entry's tar under `~/.cache`, and the run artifact's under the runner's temp directory.
const GITHUB: cigen::outputs::Dialect = cigen::outputs::Dialect {
    error: r#"cigen_error() { echo "::error title=$1::$2"; }"#,
    cache_dir: "$HOME/.cache/cigen/outputs",
    run_dir: "${RUNNER_TEMP:-/tmp}/cigen-outputs",
    cache_source: "its cache entry ($CIGEN_KEY)",
    run_source: "its run artifact (cigen-outputs-$CIGEN_PRODUCER)",
    skipped_fix: "The plan looks the entry up when the run starts and this job restores it later, so an entry GitHub evicted in between (unused for 7 days, or past the repository's cache limit) is the expected cause, not a bug. Re-run all jobs to run $CIGEN_PRODUCER again and save a fresh entry, or start the workflow by hand with cigen_force.",
    ran_fix: ": deleted, expired (it's kept for a day, so a re-run of failed jobs later than that needs Re-run all jobs), or its upload failed. Re-run all jobs to run $CIGEN_PRODUCER again and upload them afresh.",
    matched_key: true,
};

static PACK: LazyLock<String> = LazyLock::new(|| GITHUB.pack());
static CLEAR: LazyLock<String> = LazyLock::new(|| GITHUB.clear());
static UNPACK: LazyLock<String> = LazyLock::new(|| GITHUB.unpack());

/// The producer's checks and its tar (`Dialect::pack`).
pub(super) fn pack() -> &'static str {
    &PACK
}

/// Deletes any tar an earlier job left (`Dialect::clear`).
pub(super) fn clear() -> &'static str {
    &CLEAR
}

/// Unpacks and checks a producer's outputs (`Dialect::unpack`).
pub(super) fn unpack() -> &'static str {
    &UNPACK
}

/// The shared files of [`clear`], [`unpack`] and [`pack`], for a job that reads the shared files
/// (`crate::scripts::step_scripts`). bash scripts (`set -euo pipefail`), so `.bash`, which the
/// POSIX checks of the `.sh` scripts leave out.
pub(crate) const CLEAR_SCRIPT: &str = ".github/cigen/outputs-clear.bash";
pub(crate) const UNPACK_SCRIPT: &str = ".github/cigen/outputs-unpack.bash";
pub(crate) const PACK_SCRIPT: &str = ".github/cigen/outputs-pack.bash";

/// A step's `run:` for `script` (`inline` its text): the lines that check and run the shared
/// file ([`crate::scripts::checked_command`]), or the whole script for a job that can't read the
/// shared files.
pub(super) fn run(script: &str, inline: &str, scripts: crate::scripts::StepScripts) -> String {
    match scripts {
        crate::scripts::StepScripts::Shared => {
            crate::scripts::checked_command("bash", script, &file(script), "")
        }
        crate::scripts::StepScripts::Inline => inline.to_string(),
    }
}

/// The shared file at `script`, one of [`CLEAR_SCRIPT`], [`UNPACK_SCRIPT`] and [`PACK_SCRIPT`]:
/// it stops at its first failing command, a failing pipe's included.
fn file(script: &str) -> String {
    let (what, body) = match script {
        CLEAR_SCRIPT => (
            "Deletes a producer's outputs tar an earlier job left: bash outputs-clear.bash, with CIGEN_PRODUCER set.",
            clear(),
        ),
        UNPACK_SCRIPT => (
            "Unpacks and checks a producer's outputs: bash outputs-unpack.bash, with the CIGEN_* variables set.",
            unpack(),
        ),
        PACK_SCRIPT => (
            "Checks and packs a job's outputs: bash outputs-pack.bash, with CIGEN_JOB and CIGEN_OUTPUTS set.",
            pack(),
        ),
        other => unreachable!("no restored-needs script {other}"),
    };
    format!(
        "#!/bin/bash\n{}set -eo pipefail\n{body}",
        crate::scripts::header(what)
    )
}

/// The shared files, by path, with their contents.
pub(crate) fn files() -> [(&'static str, String); 3] {
    [CLEAR_SCRIPT, UNPACK_SCRIPT, PACK_SCRIPT].map(|script| (script, file(script)))
}

#[cfg(test)]
#[path = "restore_scripts_tests.rs"]
mod tests;
