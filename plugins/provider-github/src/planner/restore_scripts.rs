//! The bash scripts of `restore.rs`: a producer packs its outputs into a tar, and a job that
//! takes them unpacks it and checks every output. Values come in through the environment
//! (`CIGEN_*`), never pasted into the script. Both run on Linux runners only (`restore.rs`).

/// Sets `missing` to each line of `$CIGEN_OUTPUTS` that matches nothing, or only directories
/// with no file anywhere in them, and `found` to every path the lines match. A line is matched
/// as a glob in the workspace (`**` included). A match that is a symlink, or under one, is left
/// out and listed in `linked`: a tar would keep the link, and unpacking through it could write
/// outside the workspace.
const FIND: &str = r#"shopt -s nullglob dotglob globstar
missing=()
found=()
linked=()
root=$(pwd -P)
while IFS= read -r output; do
  [ -n "$output" ] || continue
  IFS=$'\n'
  matches=($output)
  unset IFS
  made=false
  for match in "${matches[@]}"; do
    real=$(cd "$(dirname -- "$match")" 2>/dev/null && pwd -P)/$(basename -- "$match")
    if [ -L "$match" ] || [ "$real" != "$root/${match%/}" ]; then
      linked+=("$match")
      continue
    fi
    if [ -f "$match" ] || { [ -d "$match" ] && [ -n "$(find "$match" ! -type d -print -quit)" ]; }; then
      made=true
      found+=("$match")
    fi
  done
  $made || missing+=("$output")
done <<< "$CIGEN_OUTPUTS"
"#;

/// Checks the producer made every output, then packs them into the tar its cache entry holds and
/// copies it where its upload takes it from.
pub(super) fn pack() -> String {
    format!(
        r#"set -uo pipefail
{FIND}if [ ${{#linked[@]}} -gt 0 ]; then
  echo "::error title=cigen: ${{CIGEN_JOB}}'s outputs go through a symlink::$CIGEN_JOB lists outputs in artifacts: that are, or are under, a symlink (${{linked[*]}}), which cigen won't pack: unpacked, it could write outside the workspace. List the directory the link points to, inside the checkout, in place of the link."
  exit 1
fi
if [ ${{#missing[@]}} -gt 0 ]; then
  echo "::error title=cigen: ${{CIGEN_JOB}}'s outputs are missing::$CIGEN_JOB lists ${{missing[*]}} in artifacts:, but its steps made no file there (or only empty directories), so its pass can't be recorded with them. Fix the path in artifacts:, or remove it."
  exit 1
fi
mkdir -p "$HOME/.cache/cigen/outputs" "${{RUNNER_TEMP:-/tmp}}/cigen-outputs"
tar -cf "$HOME/.cache/cigen/outputs/$CIGEN_JOB.tar" -- "${{found[@]}}"
cp "$HOME/.cache/cigen/outputs/$CIGEN_JOB.tar" "${{RUNNER_TEMP:-/tmp}}/cigen-outputs/"
"#
    )
}

/// Unpacks a producer's outputs, from its run artifact when it ran or its cache entry when the
/// plan skipped it, and fails with the cause and the fix when the tar or an output is missing.
pub(super) fn unpack() -> String {
    format!(
        r#"set -uo pipefail
if [ -n "$CIGEN_SKIPPED" ]; then
  tar_file="$HOME/.cache/cigen/outputs/$CIGEN_PRODUCER.tar"
  source="its cache entry ($CIGEN_KEY)"
else
  tar_file="${{RUNNER_TEMP:-/tmp}}/cigen-outputs/$CIGEN_PRODUCER.tar"
  source="its run artifact (cigen-outputs-$CIGEN_PRODUCER)"
fi
fail() {{
  if [ -n "$CIGEN_SKIPPED" ]; then
    echo "::error title=cigen: ${{CIGEN_PRODUCER}}'s outputs are missing::$CIGEN_JOB uses the outputs of $CIGEN_PRODUCER, which the plan skipped on its pass for hash $CIGEN_HASH, but $1. The plan looks the entry up when the run starts and this job restores it later, so an entry GitHub evicted in between (unused for 7 days, or past the repository's cache limit) is the expected cause, not a bug. Re-run all jobs to run $CIGEN_PRODUCER again and save a fresh entry, or start the workflow by hand with cigen_force."
  else
    echo "::error title=cigen: ${{CIGEN_PRODUCER}}'s outputs are missing::$CIGEN_JOB uses the outputs of $CIGEN_PRODUCER, which ran in this run, but $1: deleted, expired (it's kept for a day), or its upload failed. Re-run all jobs to run $CIGEN_PRODUCER again and upload them afresh."
  fi
  exit 1
}}
[ -f "$tar_file" ] || fail "$source is gone"
tar -xf "$tar_file" || fail "$source couldn't be unpacked"
{FIND}[ ${{#missing[@]}} -eq 0 ] || fail "$source has no ${{missing[*]}}"
"#
    )
}
