//! The shell lines that keep cigen's state in a job's checkout (`.cigen/skip-cache/`,
//! `.cigen/cache/`, and `.cigen/bin/`, where jobs put the cigen an install job built) out of
//! `git status` and untracked-file checks, by adding them to the repository's `info/exclude`.
//!
//! - `git rev-parse --git-path info/exclude` finds the file, so a worktree or a submodule's
//!   checkout works too; outside git, or without git, it does nothing.
//! - Each entry goes in once, a CRLF line counting too, and a last line without a newline gets
//!   one first, so the user's own last entry stays whole.
//! - A file it can't write (read-only) gives a warning, never a failed step: the lines run under
//!   `set -e` in the steps that put cigen on the runner.
//!
//! The entries are anchored to the repository's root, so state under another directory (a job
//! whose `defaults.run.working-directory` is `app` keeps it in `app/.cigen/`) isn't excluded.

/// The lines, for `sh` or `bash`, from the checkout's root. Short, without comments: some jobs
/// carry them inline. `tr` drops a CRLF line's `\r`, so an entry already there counts.
pub const STATE_EXCLUDE: &str = r#"cigen_x(){
e=$(git rev-parse --git-path info/exclude 2>/dev/null)||return 0
mkdir -p "$(dirname "$e")"||return 1
[ ! -s "$e" ]||[ -z "$(tail -c1 "$e")" ]||echo>>"$e"||return 1
for s in skip-cache cache bin;do
tr -d '\r'<"$e"|grep -qxF ".cigen/$s/"||echo ".cigen/$s/">>"$e"||return 1
done
}
cigen_x 2>/dev/null||echo "cigen: couldn't add its state to $e, so it may show in git status">&2
"#;
