//! The bash scripts of `restore.rs`: a producer packs its outputs into a tar, and a job that
//! takes them unpacks it and checks every output. Values come in through the environment
//! (`CIGEN_*`), never pasted into the script. Both run on Linux runners only (`restore.rs`), under
//! `set -euo pipefail`, and fail with the cause and the fix.
//!
//! Only files git doesn't track are packed (`git ls-files --others`, ignored files included): a
//! tracked file under an output comes from each job's own checkout of its commit, which may have
//! changed it without changing the producer's hash. The dependent first deletes what git
//! doesn't track under each output (a runner that keeps its workspace may hold an earlier job's
//! copies), then unpacks with `--skip-old-files`, so a file its checkout has always wins. It checks the tar holds a file
//! (not only directories) under every output. Validation leaves only plain paths inside the checkout, never `.git`
//! (`src/config/artifacts.rs`).

/// The producer's checks and its tar. An output that is, is under, or holds a symlink is
/// refused (a tar keeps a link, and unpacking through it could write outside the workspace),
/// and so is one under which the job's steps made no file git doesn't track.
pub(super) fn pack() -> &'static str {
    r#"set -euo pipefail
# Whether a path is a symlink or sits under one, part by part (validation leaves only plain
# relative parts), so a link above an output that doesn't exist yet counts too.
under_link() {
  local path="" part rest="$1"
  while [ -n "$rest" ]; do
    part=${rest%%/*}
    if [ "$part" = "$rest" ]; then rest=""; else rest=${rest#*/}; fi
    path=${path:+$path/}$part
    if [ -L "$path" ]; then return 0; fi
  done
  return 1
}
list=$(mktemp)
found=$(mktemp)
missing=()
linked=()
nested=()
submodules=()
# Submodules (gitlinks, mode 160000): their files are another repository's, which neither
# `ls-files --others` lists nor `git clean` enters.
gitlinks=$(git ls-files -s -z | tr '\0' '\n' | awk '$1 == "160000" { sub(/^[^\t]*\t/, ""); print }')
while IFS= read -r output; do
  [ -n "$output" ] || continue
  output=${output%/}
  if under_link "$output"; then
    linked+=("$output")
    continue
  fi
  if printf '%s\n' "$gitlinks" | awk -v p="$output" '$0 != "" && ($0 == p || index($0, p "/") == 1 || index(p, $0 "/") == 1) { found = 1 } END { exit !found }'; then
    submodules+=("$output")
    continue
  fi
  GIT_LITERAL_PATHSPECS=1 git ls-files --others -z -- "$output" > "$found"
  if [ ! -s "$found" ]; then
    missing+=("$output")
    continue
  fi
  while IFS= read -r -d '' file; do
    if [ -L "$file" ]; then linked+=("$file"); fi
    case "$file" in */) nested+=("$file") ;; esac
  done < "$found"
  cat "$found" >> "$list"
done <<< "$CIGEN_OUTPUTS"
if [ ${#linked[@]} -gt 0 ]; then
  echo "::error title=cigen: ${CIGEN_JOB}'s outputs hold a symlink::$CIGEN_JOB lists outputs in artifacts: that are, are under, or hold a symlink (${linked[*]}), which cigen won't pack: unpacked, a link could write outside the workspace. List what the link points to, inside the checkout, in place of the link, or have the job's steps copy the file there."
  exit 1
fi
if [ ${#submodules[@]} -gt 0 ]; then
  echo "::error title=cigen: ${CIGEN_JOB}'s outputs hold a submodule::$CIGEN_JOB lists outputs in artifacts: that are, are in or hold a git submodule (${submodules[*]}), whose files cigen can't hand on: they're another repository's, so neither the pack nor the clean-up before unpacking sees them. List paths outside the submodule, or have the job's steps copy what it builds out of it."
  exit 1
fi
if [ ${#nested[@]} -gt 0 ]; then
  echo "::error title=cigen: ${CIGEN_JOB}'s outputs hold a git repository::$CIGEN_JOB's outputs hold a git repository of their own (${nested[*]}), which cigen won't pack: it would carry that repository's .git, and links git doesn't list. Delete its .git in the job's steps, or list only the files it builds in artifacts:."
  exit 1
fi
if [ ${#missing[@]} -gt 0 ]; then
  echo "::error title=cigen: ${CIGEN_JOB}'s outputs are missing::$CIGEN_JOB lists ${missing[*]} in artifacts:, but its steps made no file there that git doesn't track (files in the commit come from each job's own checkout), so its pass can't be recorded with them. Fix the path in artifacts:, or remove it."
  exit 1
fi
# Nested outputs (`a` and `a/b`) list the same files twice.
sort -z -u -o "$list" "$list"
mkdir -p "$HOME/.cache/cigen/outputs" "${RUNNER_TEMP:-/tmp}/cigen-outputs"
if ! tar --null -T "$list" -cf "$HOME/.cache/cigen/outputs/$CIGEN_JOB.tar"; then
  echo "::error title=cigen: ${CIGEN_JOB}'s outputs couldn't be packed::tar failed on $CIGEN_JOB's outputs (it says why above: a file it couldn't read, or one a step was still writing), so its pass isn't recorded. Make every output readable, and wait for every background step that writes one before the job ends."
  exit 1
fi
cp "$HOME/.cache/cigen/outputs/$CIGEN_JOB.tar" "${RUNNER_TEMP:-/tmp}/cigen-outputs/"
"#
}

/// Deletes any copy of a producer's tar a job could find before it downloads or restores one:
/// a self-hosted runner keeps its home, so a tar from an earlier job, of any hash, may be there.
pub(super) fn clear() -> &'static str {
    r#"rm -f "$HOME/.cache/cigen/outputs/$CIGEN_PRODUCER.tar" "${RUNNER_TEMP:-/tmp}/cigen-outputs/$CIGEN_PRODUCER.tar"
"#
}

/// Unpacks a producer's outputs, from its run artifact when it ran or the exact cache entry the
/// plan matched when the plan skipped it, and fails with the cause and the fix when the tar or
/// an output in it is missing.
pub(super) fn unpack() -> &'static str {
    r#"set -euo pipefail
# Whether a path is a symlink or sits under one, part by part (validation leaves only plain
# relative parts), so a link above an output that doesn't exist yet counts too.
under_link() {
  local path="" part rest="$1"
  while [ -n "$rest" ]; do
    part=${rest%%/*}
    if [ "$part" = "$rest" ]; then rest=""; else rest=${rest#*/}; fi
    path=${path:+$path/}$part
    if [ -L "$path" ]; then return 0; fi
  done
  return 1
}
if [ -n "$CIGEN_SKIPPED" ]; then
  tar_file="$HOME/.cache/cigen/outputs/$CIGEN_PRODUCER.tar"
  source="its cache entry ($CIGEN_KEY)"
else
  tar_file="${RUNNER_TEMP:-/tmp}/cigen-outputs/$CIGEN_PRODUCER.tar"
  source="its run artifact (cigen-outputs-$CIGEN_PRODUCER)"
fi
fail() {
  if [ -n "$CIGEN_SKIPPED" ]; then
    echo "::error title=cigen: ${CIGEN_PRODUCER}'s outputs are missing::$CIGEN_JOB uses the outputs of $CIGEN_PRODUCER, which the plan skipped on its pass for hash $CIGEN_HASH, but $1. The plan looks the entry up when the run starts and this job restores it later, so an entry GitHub evicted in between (unused for 7 days, or past the repository's cache limit) is the expected cause, not a bug. Re-run all jobs to run $CIGEN_PRODUCER again and save a fresh entry, or start the workflow by hand with cigen_force."
  else
    echo "::error title=cigen: ${CIGEN_PRODUCER}'s outputs are missing::$CIGEN_JOB uses the outputs of $CIGEN_PRODUCER, which ran in this run, but $1: deleted, expired (it's kept for a day, so a re-run of failed jobs later than that needs Re-run all jobs), or its upload failed. Re-run all jobs to run $CIGEN_PRODUCER again and upload them afresh."
  fi
  exit 1
}
# The restore only warns on a miss: only the key it restored counts.
if [ -n "$CIGEN_SKIPPED" ] && [ "$CIGEN_RESTORED" != "$CIGEN_KEY" ]; then fail "$source is gone"; fi
[ -f "$tar_file" ] || fail "$source is gone"
listed=$(tar -tf "$tar_file") || fail "$source couldn't be read"
missing=()
while IFS= read -r output; do
  [ -n "$output" ] || continue
  output=${output%/}
  if ! printf '%s\n' "$listed" | awk -v p="$output" '($0 == p || index($0, p "/") == 1) && $0 !~ /\/$/ { found = 1 } END { exit !found }'; then
    missing+=("$output")
  fi
done <<< "$CIGEN_OUTPUTS"
[ ${#missing[@]} -eq 0 ] || fail "$source has no ${missing[*]}"
# A tracked symlink at or above an output would let the tar write outside the checkout.
linked=()
while IFS= read -r output; do
  [ -n "$output" ] || continue
  if under_link "${output%/}"; then linked+=("${output%/}"); fi
done <<< "$CIGEN_OUTPUTS"
if [ ${#linked[@]} -gt 0 ]; then
  echo "::error title=cigen: ${CIGEN_PRODUCER}'s outputs would go through a symlink::$CIGEN_JOB's checkout has a symlink at or above ${linked[*]}, where it would unpack ${CIGEN_PRODUCER}'s outputs, and the tar could write outside the checkout through it. Make the path a plain directory in the commit, or list a path that isn't under a link in artifacts:."
  exit 1
fi
# A runner that keeps its workspace (`clean: false`) may hold untracked files under an output
# from an earlier job, which `--skip-old-files` would keep in place of the tar's. Only tracked
# files, from this job's own checkout, may win.
while IFS= read -r output; do
  [ -n "$output" ] || continue
  output=${output%/}
  if ! GIT_LITERAL_PATHSPECS=1 git clean -ffdxq -- "$output"; then
    echo "::error title=cigen: ${CIGEN_PRODUCER}'s outputs couldn't be placed::$CIGEN_JOB couldn't delete the files git doesn't track under $output before unpacking ${CIGEN_PRODUCER}'s outputs (git says why above), so a file an earlier job left there could stand in for one of them. The job must check out a git repository, and $output can't be under a symlink."
    exit 1
  fi
done <<< "$CIGEN_OUTPUTS"
tar --skip-old-files -xf "$tar_file" || fail "$source couldn't be unpacked"
"#
}

#[cfg(test)]
#[path = "restore_scripts_tests.rs"]
mod tests;
