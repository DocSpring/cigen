//! The shell lines that keep cigen's state in a job's checkout (`.cigen/skip-cache/`,
//! `.cigen/cache/`, and `.cigen/bin/`, where jobs put the cigen an install job built) out of
//! `git status` and untracked-file checks, by adding them to the repository's `info/exclude`.
//!
//! - `git rev-parse --git-path info/exclude` finds the file, so a worktree or a submodule's
//!   checkout works too; outside git, or without git, it does nothing.
//! - Each entry goes in once, and a last line without a newline gets one first, so the user's
//!   own last entry stays whole.
//! - A file it can't write (read-only) gives a warning, never a failed step: the lines run under
//!   `set -e` in the steps that put cigen on the runner.
//!
//! The entries are anchored to the repository's root, so state under another directory (a job
//! whose `defaults.run.working-directory` is `app` keeps it in `app/.cigen/`) isn't excluded.

/// The lines, for `sh` or `bash`, from the checkout's root.
pub const STATE_EXCLUDE: &str = r#"# Keep cigen's state out of `git status` and untracked-file checks.
cigen_exclude() {
  exclude=$(git rev-parse --git-path info/exclude 2>/dev/null) || return 0
  mkdir -p "$(dirname "$exclude")" || return 1
  if [ -s "$exclude" ] && [ -n "$(tail -c 1 "$exclude")" ]; then
    printf '\n' >> "$exclude" || return 1
  fi
  for state in .cigen/skip-cache/ .cigen/cache/ .cigen/bin/; do
    grep -qxF "$state" "$exclude" 2>/dev/null || printf '%s\n' "$state" >> "$exclude" || return 1
  done
}
cigen_exclude 2>/dev/null || echo "cigen: couldn't add its state to $exclude, so it may show in git status" >&2
"#;
