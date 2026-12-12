//! Maven's own settings above the poms. Maven reads `.mvn/` (`maven.config`, `jvm.config`,
//! extensions) from the nearest folder up from where it runs that has one, so a `.mvn` above
//! `path` counts as much as `path`'s own. cigen hashes `.mvn/**` in `path` and in every folder
//! above it: an extra one only reruns a job that needn't have.
//!
//! `maven.config` can name a settings or toolchains file (`-s ci/settings.xml`), whose mirrors and
//! profiles change what the build resolves. A file named there is an input too. Maven reads a
//! relative path from the folder it runs in, so cigen takes both that (`path`) and the folder
//! holding `.mvn`. A path outside the repository (`~/.m2/settings.xml`, an absolute one) is the
//! runner's own and isn't hashed.
use crate::modules::{in_path, paths};
use anyhow::{Result, bail};
use std::path::Path;

/// The options whose value is a file Maven reads its settings or toolchains from.
const FILE_OPTIONS: &[&str] = &[
    "-s",
    "--settings",
    "-gs",
    "--global-settings",
    "-t",
    "--toolchains",
    "-gt",
    "--global-toolchains",
];

/// The properties that name the folder holding `.mvn`, Maven's project root.
const ROOT_PROPERTIES: &[&str] = &[
    "${maven.multiModuleProjectDirectory}",
    "${session.rootDirectory}",
];

/// The inputs for `.mvn/**` in `path` and every folder above it.
pub(super) fn folders(path: &str) -> Vec<String> {
    paths::dirs_up(path)
        .iter()
        .map(|dir| in_path(dir, ".mvn/**"))
        .collect()
}

/// The files a `.mvn/maven.config` in `path` or a folder above it names with `-s` and its kin.
pub(super) fn named_files(root: &Path, path: &str) -> Result<Vec<String>> {
    let mut files = Vec::new();
    for dir in paths::dirs_up(path) {
        let config = in_path(&dir, ".mvn/maven.config");
        let Some(text) = crate::tree::read_to_string(root, Path::new(&config))? else {
            continue;
        };
        for value in values(&text) {
            files.extend(resolve(&config, &dir, path, &value)?);
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

/// The values `maven.config` gives the file options, as `-s file`, `-s=file` or `--settings=file`.
fn values(text: &str) -> Vec<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut values = Vec::new();
    for (index, word) in words.iter().enumerate() {
        let unquoted = |value: &str| value.trim_matches(|c| c == '"' || c == '\'').to_string();
        if FILE_OPTIONS.contains(word) {
            if let Some(value) = words.get(index + 1) {
                values.push(unquoted(value));
            }
        } else if let Some((option, value)) = word.split_once('=')
            && FILE_OPTIONS.contains(&option)
        {
            values.push(unquoted(value));
        }
    }
    values
}

/// The repository paths `value`, named in `config` in `dir`'s `.mvn`, can mean: from `dir` and
/// from `path`, where Maven runs.
fn resolve(config: &str, dir: &str, path: &str, value: &str) -> Result<Vec<String>> {
    let mut value = value.to_string();
    let mut base = None;
    for property in ROOT_PROPERTIES {
        if let Some(rest) = value.strip_prefix(property) {
            value = rest.trim_start_matches('/').to_string();
            base = Some(dir);
        }
    }
    if value.contains("${") {
        bail!(
            "`{config}` names the file `{value}` with a property cigen can't read, so it can't hash the file; write the path relative to the project, or from `${{maven.multiModuleProjectDirectory}}`"
        );
    }
    let bases = match base {
        Some(dir) => vec![dir],
        None => vec![dir, path],
    };
    Ok(bases
        .into_iter()
        .filter_map(|base| paths::relative(base, &value))
        .map(|file| paths::anchored(".", &file))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_of_the_option_is_read() {
        let text =
            "-T4 -s ci/settings.xml\n--toolchains=\"tc.xml\" --batch-mode\n-gs /etc/m2.xml\n";
        assert_eq!(values(text), ["ci/settings.xml", "tc.xml", "/etc/m2.xml"]);
    }

    #[test]
    fn a_relative_file_is_read_from_both_folders_and_a_file_outside_is_not() {
        let from = |value| resolve("x/.mvn/maven.config", ".", "service", value).unwrap();
        assert_eq!(
            from("ci/settings.xml"),
            ["ci/settings.xml", "service/ci/settings.xml"]
        );
        assert_eq!(
            from("settings.xml"),
            ["/settings.xml", "service/settings.xml"]
        );
        assert_eq!(
            from("${maven.multiModuleProjectDirectory}/ci/settings.xml"),
            ["ci/settings.xml"]
        );
        assert!(from("/etc/settings.xml").is_empty());
        let error = resolve(".mvn/maven.config", ".", ".", "${env.CI_DIR}/s.xml").unwrap_err();
        assert!(
            format!("{error:#}").contains("relative to the project"),
            "{error:#}"
        );
    }
}
