//! Where cigen keeps its runner state on GitHub Actions: out of the checkout, so a job that
//! walks the checkout (a formatter, an untracked-files check, `git status --ignored`) never sees
//! it (#318). Every path the generated steps use comes from here, so the planner, the gate's
//! record and save steps and an in-job skip flow can't disagree.
//!
//! - **Pass markers** go under `~/.cache/cigen/skip-cache/<job>`. actions/cache's version hashes
//!   the `path:` strings exactly as written (`getCacheVersion` in the toolkit's
//!   `packages/cache/src/internal/cacheUtils.ts`), so the string must be the same everywhere a
//!   job's key is saved or looked up. `${{ runner.temp }}` isn't: in a container job the runner
//!   rewrites the `runner` context to container paths (`UpdatePathsInExpressionValues` in
//!   actions/runner's `ExecutionContext.cs`), `/__w/_temp` against `/home/runner/work/_temp`.
//!   A relative `../../_temp` would be the same string, but `@actions/glob` refuses `..`
//!   segments (`fixupPattern` in `packages/glob/src/internal-pattern.ts`). `~` is one string,
//!   and each side expands it to its own home: the cache action through `os.homedir()`, a step
//!   through `$HOME`. A job container's `HOME` is `/github/home`, mounted from the runner's
//!   temp directory, so it's new each job (`ContainerOperationProvider.cs`).
//! - On a self-hosted runner `HOME` persists, and two repositories, or two runs of one job, can
//!   share a marker directory. A skip depends only on the cache key hitting, never on what's in
//!   the directory, and the record step empties it before it writes, so a marker left behind can't skip a
//!   job. Two runs of one job at once can lose a record, which only costs a rerun.
//! - **The file-hash cache** (`cigen hash --cache`) and **the cigen an install job built** go
//!   under `$RUNNER_TEMP/cigen`, which the runner empties every job: only cigen's own steps read
//!   them, so no cache version is involved, and nothing from another job or repository is ever
//!   run. A release cigen installs there too (`install.rs`).

/// The directory job `job`'s pass marker goes in, as actions/cache's `path:`.
pub(crate) fn marker_dir(job: &str) -> String {
    format!("~/.cache/cigen/skip-cache/{job}")
}

/// [`marker_dir`] for a shell step, double-quoted where it holds `$1` or a job id.
pub(crate) fn marker_dir_sh(job: &str) -> String {
    format!("\"$HOME/.cache/cigen/skip-cache/{job}\"")
}

/// cigen's own state directory for a shell step: `$RUNNER_TEMP/cigen`.
pub(crate) const STATE_DIR_SH: &str = "\"${RUNNER_TEMP:-/tmp}/cigen\"";

/// The file-hash cache `cigen hash --cache` reads and writes, for a shell step.
pub(crate) const FILE_HASHES_SH: &str = "\"${RUNNER_TEMP:-/tmp}/cigen/file-hashes.json\"";

/// Where the install job's build is downloaded, as actions/download-artifact's `path:`.
pub(crate) const BIN_DOWNLOAD: &str = "${{ runner.temp }}/cigen/bin";

/// [`BIN_DOWNLOAD`] for a shell step.
pub(crate) const BIN_SH: &str = "\"${RUNNER_TEMP:-/tmp}/cigen/bin\"";

/// The shell lines that record job `job`'s pass marker for `$JOB_HASH`: a file named by the hash,
/// holding the date and then the commit that passed (`$GITHUB_SHA`), which a stand-in reads
/// (#642). A marker from before #642 holds only the date. A skip depends on the key, never on
/// the content. A home cigen can't write (a container that runs as a user who doesn't own
/// `/github/home`) warns and records nothing, so the job stays green and runs next time; it
/// never fails the job.
pub(crate) fn record_lines(job: &str) -> String {
    let dir = marker_dir_sh(job);
    format!(
        "rm -rf {dir} 2>/dev/null || true\n\
         if ! {{ mkdir -p {dir} && {{ date; printf '%s\\n' \"${{GITHUB_SHA:-}}\"; }} > {dir}/\"$JOB_HASH\"; }} 2>/dev/null; then\n  \
         echo \"::warning::cigen couldn't write its pass marker under $HOME, so this pass isn't recorded and the job runs next time\"\n\
         fi\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_marker_path_is_one_string_with_no_expression() {
        assert_eq!(marker_dir("test"), "~/.cache/cigen/skip-cache/test");
        assert!(!marker_dir("test").contains("${{"));
        assert!(!marker_dir("test").contains(".."));
    }

    #[test]
    fn the_shell_marker_path_is_the_cache_path_under_home() {
        assert_eq!(
            marker_dir_sh("test"),
            format!("\"{}\"", marker_dir("test").replacen('~', "$HOME", 1))
        );
    }
}
