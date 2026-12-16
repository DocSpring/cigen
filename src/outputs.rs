//! The bash scripts that hand a producer's outputs to the jobs that need them, shared by the
//! providers (DIRECTION.md, "Restoring a skipped producer's outputs"): a producer packs its
//! outputs into a tar, and a job that takes them unpacks it and checks every output. Values come
//! in through the environment (`CIGEN_*`), never pasted into the script. Each runs under
//! `set -euo pipefail` and fails with the cause and the fix. A provider's [`Dialect`] gives the
//! error format, where the tars live and the fix for each kind of miss.
//!
//! Only files git doesn't track are packed (`git ls-files --others`, ignored files included): a
//! tracked file under an output comes from each job's own checkout of its commit, which may have
//! changed it without changing the producer's hash. The dependent first deletes what git
//! doesn't track under each output (a runner that keeps its workspace may hold an earlier job's
//! copies), then unpacks with `--skip-old-files`, so a file its checkout has always wins. It
//! checks the tar against the manifest the pack wrote as its last member, so a tar cut short at a
//! member boundary fails (#741), and checks it holds a file (not only directories) under every output. Validation leaves only
//! plain paths inside the checkout, never `.git` (`src/config/artifacts.rs`).

pub mod circleci;

/// What differs between providers. Every text is shell, pasted into the scripts as it is.
pub struct Dialect {
    /// Defines `cigen_error <title> <message>`, which reports an error in the provider's format.
    pub error: &'static str,
    /// The directory holding the tar a cache entry saves and restores.
    pub cache_dir: &'static str,
    /// The directory holding the tar this run hands on when the producer ran; the same as
    /// `cache_dir` where one directory does both.
    pub run_dir: &'static str,
    /// Where the tar came from when the plan skipped the producer, for the error.
    pub cache_source: &'static str,
    /// Where the tar came from when the producer ran, for the error.
    pub run_source: &'static str,
    /// The cause and the fix when the plan skipped the producer and its tar is missing.
    pub skipped_fix: &'static str,
    /// The cause and the fix when the producer ran and its tar is missing, after "but ... ".
    pub ran_fix: &'static str,
    /// The GNU tar the unpack runs: `tar`, or `gtar` on macOS, whose `tar` is bsdtar without
    /// `--skip-old-files`. The pack always runs on Linux.
    pub tar: &'static str,
    /// Whether the restore names the key it matched (`$CIGEN_RESTORED`), which must be the
    /// planned `$CIGEN_KEY`, since a restore only warns on a miss.
    pub matched_key: bool,
}

impl Dialect {
    fn fill(&self, script: &str) -> String {
        let separate = self.run_dir != self.cache_dir;
        let either = |text: String| if separate { text } else { String::new() };
        let matched = if self.matched_key {
            "# The restore only warns on a miss: only the key it restored counts.\nif [ -n \"$CIGEN_SKIPPED\" ] && [ \"$CIGEN_RESTORED\" != \"$CIGEN_KEY\" ]; then fail \"$source is gone\"; fi\n"
        } else {
            ""
        };
        let value = |name: &str| -> String {
            match name {
                "RUN_MKDIR" => either(format!(" \"{}\"", self.run_dir)),
                "COPY" => either(format!(
                    "cp \"{}/$CIGEN_JOB.tar\" \"{}/\"\n",
                    self.cache_dir, self.run_dir
                )),
                "RUN_CLEAR" => either(format!(" \"{}/$CIGEN_PRODUCER.tar\"", self.run_dir)),
                "MATCHED_KEY" => matched.to_string(),
                "CACHE_SOURCE" => self.cache_source.to_string(),
                "RUN_SOURCE" => self.run_source.to_string(),
                "SKIPPED_FIX" => self.skipped_fix.to_string(),
                "RAN_FIX" => self.ran_fix.to_string(),
                "CACHE" => self.cache_dir.to_string(),
                "RUN" => self.run_dir.to_string(),
                "TAR" => self.tar.to_string(),
                other => panic!("the outputs scripts have no marker `@{other}@`"),
            }
        };
        // One pass over the template, so a dialect's own text is never read for markers.
        let mut filled = String::new();
        let mut rest = script;
        while let Some(at) = rest.find('@') {
            filled.push_str(&rest[..at]);
            let after = &rest[at + 1..];
            let name_len = after
                .find(|c: char| !(c.is_ascii_uppercase() || c == '_'))
                .unwrap_or(after.len());
            if name_len > 0 && after[name_len..].starts_with('@') {
                filled.push_str(&value(&after[..name_len]));
                rest = &after[name_len + 1..];
            } else {
                filled.push('@');
                rest = after;
            }
        }
        filled.push_str(rest);
        format!("{}\n{filled}", self.error)
    }

    /// The producer's checks and its tar. An output that is, is under, or holds a symlink is
    /// refused (a tar keeps a link, and unpacking through it could write outside the
    /// workspace), and so is one under which the job's steps made no file git doesn't track.
    pub fn pack(&self) -> String {
        self.fill(PACK)
    }

    /// Deletes any copy of a producer's tar a job could find before it fetches one: a runner
    /// that keeps its home may hold a tar from an earlier job, of any hash.
    pub fn clear(&self) -> String {
        self.fill(CLEAR)
    }

    /// Unpacks a producer's outputs, from this run when it ran or the cache entry when the plan
    /// skipped it, and fails with the cause and the fix when the tar or an output in it is
    /// missing.
    pub fn unpack(&self) -> String {
        self.fill(UNPACK)
    }
}

const PACK: &str = r#"set -euo pipefail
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
  cigen_error "cigen: ${CIGEN_JOB}'s outputs hold a symlink" "$CIGEN_JOB lists outputs in artifacts: that are, are under, or hold a symlink (${linked[*]}), which cigen won't pack: unpacked, a link could write outside the workspace. List what the link points to, inside the checkout, in place of the link, or have the job's steps copy the file there."
  exit 1
fi
if [ ${#submodules[@]} -gt 0 ]; then
  cigen_error "cigen: ${CIGEN_JOB}'s outputs hold a submodule" "$CIGEN_JOB lists outputs in artifacts: that are, are in or hold a git submodule (${submodules[*]}), whose files cigen can't hand on: they're another repository's, so neither the pack nor the clean-up before unpacking sees them. List paths outside the submodule, or have the job's steps copy what it builds out of it."
  exit 1
fi
if [ ${#nested[@]} -gt 0 ]; then
  cigen_error "cigen: ${CIGEN_JOB}'s outputs hold a git repository" "$CIGEN_JOB's outputs hold a git repository of their own (${nested[*]}), which cigen won't pack: it would carry that repository's .git, and links git doesn't list. Delete its .git in the job's steps, or list only the files it builds in artifacts:."
  exit 1
fi
if [ ${#missing[@]} -gt 0 ]; then
  cigen_error "cigen: ${CIGEN_JOB}'s outputs are missing" "$CIGEN_JOB lists ${missing[*]} in artifacts:, but its steps made no file there that git doesn't track (files in the commit come from each job's own checkout), so its pass can't be recorded with them. Fix the path in artifacts:, or remove it."
  exit 1
fi
# Nested outputs (`a` and `a/b`) list the same files twice.
sort -z -u -o "$list" "$list"
mkdir -p "@CACHE@"@RUN_MKDIR@
tar_file="@CACHE@/$CIGEN_JOB.tar"
# The last member lists every other one and their count, so the unpack can tell a tar cut short
# at a member boundary, which tar itself unpacks without an error.
pack() {
  tar --null -T "$list" -cf "$tar_file" || return 1
  local listing manifest_dir appended
  # In the C locale, so the names read the same in a consumer with another locale.
  listing=$(LC_ALL=C tar -tf "$tar_file") || return 1
  manifest_dir=$(mktemp -d) || return 1
  { printf '%s\n' "$listing"; printf '%s\n' "$listing" | awk 'END { print "members " NR }'; } > "$manifest_dir/.cigen-outputs-manifest" \
    && tar -rf "$tar_file" -C "$manifest_dir" .cigen-outputs-manifest
  appended=$?
  rm -rf "$manifest_dir"
  return $appended
}
if ! pack; then
  cigen_error "cigen: ${CIGEN_JOB}'s outputs couldn't be packed" "tar failed on $CIGEN_JOB's outputs (it says why above: a file it couldn't read, or one a step was still writing), so its pass isn't recorded. Make every output readable, and wait for every background step that writes one before the job ends."
  exit 1
fi
@COPY@"#;

const CLEAR: &str = r#"rm -f "@CACHE@/$CIGEN_PRODUCER.tar"@RUN_CLEAR@
"#;

const UNPACK: &str = r#"set -euo pipefail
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
  tar_file="@CACHE@/$CIGEN_PRODUCER.tar"
  source="@CACHE_SOURCE@"
else
  tar_file="@RUN@/$CIGEN_PRODUCER.tar"
  source="@RUN_SOURCE@"
fi
fail() {
  if [ -n "$CIGEN_SKIPPED" ]; then
    cigen_error "cigen: ${CIGEN_PRODUCER}'s outputs are missing" "$CIGEN_JOB uses the outputs of $CIGEN_PRODUCER, which the plan skipped on its pass for hash $CIGEN_HASH, but $1. @SKIPPED_FIX@"
  else
    cigen_error "cigen: ${CIGEN_PRODUCER}'s outputs are missing" "$CIGEN_JOB uses the outputs of $CIGEN_PRODUCER, which ran in this run, but $1@RAN_FIX@"
  fi
  exit 1
}
@MATCHED_KEY@[ -f "$tar_file" ] || fail "$source is gone"
listed=$(@TAR@ -tf "$tar_file") || fail "$source couldn't be read"
# The pack's last member lists every other member (`Dialect::pack`): a tar cut at a member
# boundary loses it, and one with a member added or missing doesn't match it.
[ "$(printf '%s\n' "$listed" | tail -n 1)" = .cigen-outputs-manifest ] \
  || fail "$source is incomplete: its last member, the list of what the producer packed, is missing"
listed=$(printf '%s\n' "$listed" | sed '$d')
manifest=$(@TAR@ -xOf "$tar_file" .cigen-outputs-manifest) || fail "$source's list of what the producer packed couldn't be read"
# Listed in the C locale, as the pack wrote the manifest (`listed` stays in this job's locale,
# to match the outputs' names).
members=$(LC_ALL=C @TAR@ -tf "$tar_file" | sed '$d') || fail "$source couldn't be read"
expected=$(printf '%s\n' "$members"; printf '%s\n' "$members" | awk 'END { print "members " NR }')
[ "$manifest" = "$expected" ] || fail "$source doesn't hold what the producer packed: it was cut short or changed"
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
  cigen_error "cigen: ${CIGEN_PRODUCER}'s outputs would go through a symlink" "$CIGEN_JOB's checkout has a symlink at or above ${linked[*]}, where it would unpack ${CIGEN_PRODUCER}'s outputs, and the tar could write outside the checkout through it. Make the path a plain directory in the commit, or list a path that isn't under a link in artifacts:."
  exit 1
fi
# A runner that keeps its workspace (`clean: false`) may hold untracked files under an output
# from an earlier job, which `--skip-old-files` would keep in place of the tar's. Only tracked
# files, from this job's own checkout, may win.
while IFS= read -r output; do
  [ -n "$output" ] || continue
  output=${output%/}
  if ! GIT_LITERAL_PATHSPECS=1 git clean -ffdxq -- "$output"; then
    cigen_error "cigen: ${CIGEN_PRODUCER}'s outputs couldn't be placed" "$CIGEN_JOB couldn't delete the files git doesn't track under $output before unpacking ${CIGEN_PRODUCER}'s outputs (git says why above), so a file an earlier job left there could stand in for one of them. The job must check out a git repository, and $output can't be under a symlink."
    exit 1
  fi
done <<< "$CIGEN_OUTPUTS"
@TAR@ --skip-old-files --anchored --exclude=.cigen-outputs-manifest -xf "$tar_file" || fail "$source couldn't be unpacked"
"#;

#[cfg(test)]
#[path = "outputs_tests.rs"]
mod tests;
