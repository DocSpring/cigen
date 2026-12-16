//! The bash scripts of `restore.rs`, from the shared templates in `cigen::outputs`: a producer
//! packs its outputs into a tar, and a job that takes them unpacks it and checks every output.
//! The pack runs on Linux runners only. The unpack runs on Linux, or on a GitHub-hosted Windows
//! or macOS runner with a dialect of its own (`restore.rs`, `cigen::planning::restored::Unpacker`).

use cigen::planning::restored::Unpacker;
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
    tar: "tar",
    matched_key: true,
};

/// The unpack's dialect on a GitHub-hosted Windows runner, in Git Bash. `actions/cache` stores the
/// Linux producer's `~/.cache/cigen/outputs` relative to its workspace (three folders under its
/// home), so on Windows the tar lands three folders above the workspace (`D:\.cache`), not in the
/// home. Both directories go through `cygpath -u`, since GNU tar reads `D:` as a remote host.
const WINDOWS: cigen::outputs::Dialect = cigen::outputs::Dialect {
    cache_dir: "$(cygpath -u \"$GITHUB_WORKSPACE\")/../../../.cache/cigen/outputs",
    run_dir: "$(cygpath -u \"$RUNNER_TEMP\")/cigen-outputs",
    skipped_fix: "The plan looks the entry up when the run starts and this job restores it later, so an entry GitHub evicted in between (unused for 7 days, or past the repository's cache limit) is the likely cause. A Windows or macOS job finds the entry only when $CIGEN_PRODUCER runs on a GitHub-hosted Linux runner: anywhere else the entry unpacks to another folder. Re-run all jobs to run $CIGEN_PRODUCER again and save a fresh entry, or start the workflow by hand with cigen_force.",
    ..GITHUB
};

/// The unpack's dialect on a GitHub-hosted macOS runner, whose `tar` is bsdtar: GNU tar is `gtar`.
/// A hosted Mac's workspace is three folders under its home too, so the entry lands in the home,
/// but only from a producer on a GitHub-hosted Linux runner, as on Windows.
const MACOS: cigen::outputs::Dialect = cigen::outputs::Dialect {
    tar: "gtar",
    skipped_fix: WINDOWS.skipped_fix,
    ..GITHUB
};

static PACK: LazyLock<String> = LazyLock::new(|| GITHUB.pack());
static CLEAR: LazyLock<String> = LazyLock::new(|| GITHUB.clear());
static UNPACK: LazyLock<String> = LazyLock::new(|| GITHUB.unpack());
static WINDOWS_CLEAR: LazyLock<String> = LazyLock::new(|| WINDOWS.clear());
static WINDOWS_UNPACK: LazyLock<String> = LazyLock::new(|| WINDOWS.unpack());
static MACOS_UNPACK: LazyLock<String> = LazyLock::new(|| MACOS.unpack());

/// The producer's checks and its tar (`Dialect::pack`).
pub(super) fn pack() -> &'static str {
    &PACK
}

/// Deletes any tar an earlier job left (`Dialect::clear`), on Linux.
pub(super) fn clear() -> &'static str {
    &CLEAR
}

/// Unpacks and checks a producer's outputs (`Dialect::unpack`), on Linux.
pub(super) fn unpack() -> &'static str {
    &UNPACK
}

/// [`clear`] for a job that unpacks on `unpacker`. macOS's tars are where Linux's are.
pub(super) fn clear_on(unpacker: Unpacker) -> &'static str {
    match unpacker {
        Unpacker::Windows => &WINDOWS_CLEAR,
        Unpacker::Linux | Unpacker::MacOs => &CLEAR,
    }
}

/// [`unpack`] for a job that unpacks on `unpacker`.
pub(super) fn unpack_on(unpacker: Unpacker) -> &'static str {
    match unpacker {
        Unpacker::Linux => &UNPACK,
        Unpacker::Windows => &WINDOWS_UNPACK,
        Unpacker::MacOs => &MACOS_UNPACK,
    }
}

/// The shared files of [`unpack`] and [`pack`], for a job that reads the shared files
/// (`crate::scripts::step_scripts`). bash scripts (`set -euo pipefail`), so `.bash`, which the
/// POSIX checks of the `.sh` scripts leave out. [`clear`], one `rm -f`, is always shorter inline
/// than the line that would run a file (`crate::scripts::shared_is_smaller`), so it has none.
pub(crate) const UNPACK_SCRIPT: &str = ".github/cigen/outputs-unpack.bash";
pub(crate) const PACK_SCRIPT: &str = ".github/cigen/outputs-pack.bash";

/// A step's `run:` for `script` (`inline` its text): the line that runs the shared file, which
/// the job checks first (`crate::shared_files`), or the whole script for a job that can't read
/// the shared files, or where it's shorter than that line.
pub(super) fn run(script: &str, inline: &str, scripts: crate::scripts::StepScripts) -> String {
    if scripts == crate::scripts::StepScripts::Shared {
        let line = format!("bash \"$GITHUB_WORKSPACE/{script}\"\n");
        if crate::scripts::shared_is_smaller(inline, script, &line) {
            return line;
        }
    }
    inline.to_string()
}

/// The shared file at `script`, [`UNPACK_SCRIPT`] or [`PACK_SCRIPT`]:
/// it stops at its first failing command, a failing pipe's included.
fn file(script: &str) -> String {
    let (what, body) = match script {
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
pub(crate) fn files() -> [(&'static str, String); 2] {
    [UNPACK_SCRIPT, PACK_SCRIPT].map(|script| (script, file(script)))
}

#[cfg(test)]
#[path = "restore_scripts_tests.rs"]
mod tests;
