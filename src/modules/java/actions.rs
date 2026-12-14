//! The java module's two local composite actions on GitHub, which `cigen generate` writes beside
//! the shared scripts: `java-restore` sets Java up and restores Maven's caches, removing the
//! project's own artifacts from the restored repository; `java-save` removes them again and saves
//! the caches the job may save. A job that reads the shared files
//! (`cigen::skip_actions::shared_files`) carries one `uses:` step for each, in place of the eight
//! steps it would inline (`super::expand`).
//!
//! What varies between jobs reaches them as inputs: the version and distribution, the
//! `hashFiles` of the files each cache key covers, the shared clean-up script
//! (`.github/cigen/steps/java-clean-<digest>.sh`) and `save_branch`. `java-save` reads what
//! `java-restore` found from its outputs, passed as one JSON input.
//!
//! Whether a run saves is decided once, by `java-restore`'s first step, from `save_branch` and the
//! event, under the same rule as the inline steps (`modules::save_branch`): its output can't be
//! changed by any other step. The files' digest is in the action steps the module expands to,
//! so it's in the job's modules digest and hash: an action that does something else reruns
//! every job that uses it. A file edited by hand fails the job's check of cigen's files before
//! any step runs (the GitHub provider's `file_checks`).
//!
//! The files are written as prettier writes them, with either quote preference
//! (`tests/skip_actions_format.rs`), and an optional input has no `default:`: unset, it's empty.
use crate::actions::{CACHE_RESTORE, CACHE_SAVE, SETUP_JAVA, tag_of};
use crate::generated::{SCRIPT_MARKER, sha256_hex};
use crate::github_events::recording_event;

/// The directory of the action that restores the caches, from the repository's root.
pub const RESTORE: &str = ".github/cigen/java-restore";

/// The directory of the action that saves them.
pub const SAVE: &str = ".github/cigen/java-save";

/// The action file in an action's directory.
pub fn file(dir: &str) -> String {
    format!("{dir}/action.yml")
}

/// Both files, by path.
pub fn files() -> [(String, String); 2] {
    [(file(RESTORE), restore_file()), (file(SAVE), save_file())]
}

/// The digest of both files, which the action steps carry into the job's hash.
pub fn digest() -> String {
    let mut text = String::new();
    for (path, content) in files() {
        text.push_str(&format!("{path} {}\n{content}", content.len()));
    }
    sha256_hex(&text)[..16].to_string()
}

/// A pinned `uses:` value with its release tag, as the GitHub provider writes it.
fn pinned(uses: &str) -> String {
    match tag_of(uses) {
        Some(tag) => format!("{uses} # {tag}"),
        None => uses.to_string(),
    }
}

/// The files Maven's cache key covers for a project at the repository's root, quoted for
/// `hashFiles`: what a job leaves `maven-files` empty for.
pub fn root_key_files() -> String {
    (super::KEY_FILES.iter())
        .map(|file| format!("'{file}'"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// When `java-restore` says the run saves: on `save-branch` (the default branch when empty,
/// every branch for `*`; a `schedule` run counts as the default branch, whose payload has no
/// `repository`), under a trigger that runs its own ref's code.
fn saves() -> String {
    format!(
        "(inputs.save-branch == '*' || (inputs.save-branch == '' && github.event_name == 'schedule') || github.ref == format('refs/heads/{{0}}', inputs.save-branch || github.event.repository.default_branch)) && {}",
        recording_event()
    )
}

#[cfg(test)]
thread_local! {
    /// A test's text added to `java-restore`, as a change to what it does would be.
    static EDIT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Runs `f` with `text` added to `java-restore`'s file on this thread.
#[cfg(test)]
pub(crate) fn with_edit<T>(text: &str, f: impl FnOnce() -> T) -> T {
    EDIT.with(|edit| edit.replace(text.to_string()));
    let result = f();
    EDIT.with(|edit| edit.replace(String::new()));
    result
}

/// The file at `.github/cigen/java-restore/action.yml`.
pub fn restore_file() -> String {
    #[allow(unused_mut)]
    let mut text = format!(
        r#"{SCRIPT_MARKER}# Sets Java up and restores Maven's caches for the java module, without the project's own artifacts.
name: cigen java restore
description: Sets Java up, restores Maven's repository and wrapper, and removes the project's own artifacts and SNAPSHOTs from the repository.
inputs:
  distribution:
    description: The JDK distribution.
    required: true
  java-version:
    description: The Java version setup-java installs.
    required: true
  check-latest:
    description: Set to true when the version is loose, so setup-java looks for the newest release.
    required: false
  save-branch:
    description: The only branch that saves the caches; empty for the default branch, * for every branch.
    required: false
  maven-files:
    description: The hashFiles of the files Maven's cache key covers; empty for the project at the repository's root.
    required: false
  wrapper-files:
    description: The hashFiles of the wrapper's settings; empty when the project has no wrapper.
    required: false
  clean:
    description: The shared script that removes the project's artifacts and SNAPSHOTs, from the repository's root.
    required: true
outputs:
  save:
    description: true when the run saves the caches.
    value: ${{{{ steps.save.outputs.save }}}}
  maven_key:
    description: The key Maven's repository saves under.
    value: ${{{{ steps.maven.outputs.cache-primary-key }}}}
  maven_hit:
    description: true when that key was found.
    value: ${{{{ steps.maven.outputs.cache-hit }}}}
  wrapper_key:
    description: The key the wrapper's Maven saves under.
    value: ${{{{ steps.wrapper.outputs.cache-primary-key }}}}
  wrapper_hit:
    description: true when that key was found.
    value: ${{{{ steps.wrapper.outputs.cache-hit }}}}
  clean:
    description: The clean-up script, for java-save.
    value: ${{{{ inputs.clean }}}}
runs:
  using: composite
  steps:
    - name: Check whether this run saves Java's caches
      id: save
      if: {saves}
      shell: bash
      run: echo save=true >> "$GITHUB_OUTPUT"
    - name: Set up Java
      uses: {setup_java}
      with:
        distribution: ${{{{ inputs.distribution }}}}
        java-version: ${{{{ inputs.java-version }}}}
        check-latest: ${{{{ inputs.check-latest == 'true' }}}}
        cache-jdk: true
        cache-read-only: ${{{{ steps.save.outputs.save != 'true' }}}}
    - name: Restore Maven's repository
      id: maven
      uses: {restore}
      with:
        path: {repository}
        key: java-maven-v1-${{{{ runner.os }}}}-${{{{ runner.arch }}}}-${{{{ inputs.maven-files || hashFiles({root_files}) }}}}
        restore-keys: java-maven-v1-${{{{ runner.os }}}}-${{{{ runner.arch }}}}-
    - name: Remove the project's artifacts and SNAPSHOTs from Maven's repository
      shell: bash
      env:
        CIGEN_CLEAN: ${{{{ inputs.clean }}}}
      run: sh "$GITHUB_WORKSPACE/$CIGEN_CLEAN"
    - name: Restore the Maven wrapper
      id: wrapper
      if: inputs.wrapper-files != ''
      uses: {restore}
      with:
        path: {dists}
        key: java-maven-wrapper-v1-${{{{ runner.os }}}}-${{{{ runner.arch }}}}-${{{{ inputs.wrapper-files }}}}
"#,
        saves = saves(),
        root_files = root_key_files(),
        setup_java = pinned(SETUP_JAVA),
        restore = pinned(CACHE_RESTORE),
        repository = super::expand::REPOSITORY,
        dists = super::expand::DISTS,
    );
    #[cfg(test)]
    EDIT.with(|edit| text.push_str(&edit.borrow()));
    text
}

/// The file at `.github/cigen/java-save/action.yml`.
pub fn save_file() -> String {
    let saves = "fromJSON(inputs.restore).save == 'true'";
    format!(
        r#"{SCRIPT_MARKER}# Saves Maven's caches for the java module, without the project's own artifacts, where the run saves.
name: cigen java save
description: Removes the project's own artifacts and SNAPSHOTs from Maven's repository, and saves the repository and the wrapper where java-restore said the run saves and found no entry.
inputs:
  restore:
    description: The java-restore step's outputs, as JSON.
    required: true
runs:
  using: composite
  steps:
    - name: Remove the project's artifacts and SNAPSHOTs before saving
      if: {saves} && fromJSON(inputs.restore).maven_hit != 'true'
      shell: bash
      env:
        CIGEN_CLEAN: ${{{{ fromJSON(inputs.restore).clean }}}}
      run: sh "$GITHUB_WORKSPACE/$CIGEN_CLEAN"
    - name: Save Maven's repository
      if: {saves} && fromJSON(inputs.restore).maven_hit != 'true'
      uses: {save}
      with:
        path: {repository}
        key: ${{{{ fromJSON(inputs.restore).maven_key }}}}
    - name: Save the Maven wrapper
      if: {saves} && fromJSON(inputs.restore).wrapper_key != '' && fromJSON(inputs.restore).wrapper_hit != 'true'
      uses: {save}
      with:
        path: {dists}
        key: ${{{{ fromJSON(inputs.restore).wrapper_key }}}}
"#,
        save = pinned(CACHE_SAVE),
        repository = super::expand::REPOSITORY,
        dists = super::expand::DISTS,
    )
}
