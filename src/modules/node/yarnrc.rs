//! The Yarn release an rc file names, which Yarn hands the whole command to: `yarn-path` in
//! Yarn 1's `.yarnrc`, and `yarnPath` in `.yarnrc.yml`, which Yarn 1 reads too (its `getRcPaths`
//! puts a `.yarnrc.yml` beside every `.yarnrc` it reads) and Yarn 2 and later read alone. Yarn
//! reads both in the folder it runs in and each folder above it (and in the home folder and
//! `/etc`, outside the project, which no hash can cover), and resolves the path from the folder
//! of the file that names it.
//!
//! The release is an input, so a new one reruns the job. The rc file must be one git tracks
//! (and so hashed), the path must stay inside the project with every symbolic link on its way
//! followed, and the file it leads to must be tracked too: a release fetched at run time, or
//! reached through a link out of the project, would change while the hash stays the same.
use super::custom::resolve;
use crate::modules::in_path;
use anyhow::{Result, bail};
use std::path::Path;

/// The release `yarn-path` names in `dir`'s `.yarnrc`, as inputs relative to the project root.
pub fn yarn_path(root: &Path, dir: &str) -> Result<Vec<String>> {
    let config = in_path(dir, ".yarnrc");
    let Some(text) = crate::tree::read_to_string(root, Path::new(&config))? else {
        return Ok(Vec::new());
    };
    let Some(value) = setting(&text, "yarn-path") else {
        return Ok(Vec::new());
    };
    release(root, dir, &value, "yarn-path", &config)
}

/// The inputs for the release `value` names under `key` in `config`, in `dir`: the path as
/// written and the file it leads to, when a link is on the way.
pub fn release(
    root: &Path,
    dir: &str,
    value: &str,
    key: &str,
    config: &str,
) -> Result<Vec<String>> {
    if !tracked(root, config)? {
        bail!(
            "`{config}` sets `{key}`, but git doesn't track it, so cigen can't hash the Yarn that runs; commit it, or remove `{key}`"
        );
    }
    let file = resolve(dir, value, key, config)?;
    let real = real_file(root, &file).map_err(|problem| {
        anyhow::anyhow!(
            "`{key}: {value}` in `{config}` names `{file}`, {problem}, so cigen can't hash the Yarn that runs; name a file in the project"
        )
    })?;
    if !tracked(root, &real)? {
        bail!(
            "`{key}: {value}` in `{config}` names `{real}`, which git doesn't track, so cigen can't hash the Yarn that runs; commit it, or remove `{key}`"
        );
    }
    let mut inputs = vec![file, real];
    inputs.dedup();
    Ok(inputs)
}

/// Whether git tracks `file`, a path relative to the project root.
fn tracked(root: &Path, file: &str) -> Result<bool> {
    let found = crate::pathspec::list_files(root, &format!("/{file}"))?;
    Ok(found
        .iter()
        .any(|found| found.to_string_lossy().replace('\\', "/") == file))
}

/// `file` with every symbolic link on its way followed, relative to the project root: itself
/// when there's none. An error says why there's no such file in the project.
fn real_file(root: &Path, file: &str) -> std::result::Result<String, String> {
    let mut prefix = std::path::PathBuf::new();
    let mut linked = false;
    for part in file.split('/') {
        prefix.push(part);
        if crate::tree::is_link(root, &prefix).map_err(|error| error.to_string())? {
            linked = true;
            break;
        }
    }
    if !linked {
        return Ok(file.to_string());
    }
    // tree: the project root itself
    let top = root.canonicalize().map_err(|error| error.to_string())?;
    // tree: where a path through a link leads
    let real = match top.join(file).canonicalize() {
        Ok(real) => real,
        Err(_) => match crate::hashing::resolve_path(&top, &top.join(file)) {
            Ok(Some(real)) => real,
            _ => return Err("a symbolic link on its way that leads nowhere".to_string()),
        },
    };
    let inside = real
        .strip_prefix(&top)
        .map_err(|_| "a symbolic link on its way that leads out of the project".to_string())?;
    let parts: Option<Vec<&str>> = inside
        .components()
        .map(|part| part.as_os_str().to_str())
        .collect();
    parts
        .map(|parts| parts.join("/"))
        .ok_or_else(|| "a path that isn't UTF-8 through a link".to_string())
}

/// The value of `key` in a `.yarnrc`: lines of a key and a value, either one quoted, with `#`
/// comments. The last line for the key wins, as Yarn's parser overwrites earlier ones.
fn setting(text: &str, key: &str) -> Option<String> {
    let unquote = |word: &str| word.trim().trim_matches('"').to_string();
    let mut found = None;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let (name, value) = match line.strip_prefix('"') {
            Some(rest) => match rest.split_once('"') {
                Some((name, value)) => (name.to_string(), value),
                None => continue,
            },
            None => match line.split_once(char::is_whitespace) {
                Some((name, value)) => (name.to_string(), value),
                None => continue,
            },
        };
        if name == key {
            found = Some(unquote(value));
        }
    }
    found.filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yarn_path_is_read_in_each_spelling() {
        for text in [
            "yarn-path \"vendor/yarn.js\"\n",
            "yarn-path vendor/yarn.js\n",
            "\"yarn-path\" \"vendor/yarn.js\"\n",
            "# offline\nregistry \"https://registry.yarnpkg.com\"\nyarn-path   vendor/yarn.js\n",
        ] {
            assert_eq!(
                setting(text, "yarn-path").as_deref(),
                Some("vendor/yarn.js"),
                "{text}"
            );
        }
        assert_eq!(setting("# yarn-path vendor/yarn.js\n", "yarn-path"), None);
        assert_eq!(setting("yarn-offline-mirror ./cache\n", "yarn-path"), None);
    }

    fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, contents) in files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }
        dir
    }

    #[test]
    fn the_file_is_relative_to_the_yarnrc_and_must_be_in_the_project_and_present() {
        let dir = project(&[
            ("web/.yarnrc", "yarn-path \"vendor/yarn.js\"\n"),
            ("web/vendor/yarn.js", "one\n"),
        ]);
        assert_eq!(
            yarn_path(dir.path(), "web").unwrap(),
            ["web/vendor/yarn.js"]
        );
        std::fs::write(
            dir.path().join("web/.yarnrc"),
            "yarn-path \"vendor/other.js\"\n",
        )
        .unwrap();
        let error = yarn_path(dir.path(), "web").unwrap_err().to_string();
        assert!(error.contains("which git doesn't track"), "{error}");
        for outside in ["/usr/local/bin/yarn.js", "../../yarn.js", "~/yarn.js"] {
            std::fs::write(
                dir.path().join("web/.yarnrc"),
                format!("yarn-path {outside}\n"),
            )
            .unwrap();
            let error = yarn_path(dir.path(), "web").unwrap_err().to_string();
            assert!(
                error.contains("isn't a plain path inside the project"),
                "{error}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_on_the_way_is_followed_and_must_stay_in_the_project() {
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(outside.path().join("bin")).unwrap();
        std::fs::write(outside.path().join("bin/yarn.js"), "outside\n").unwrap();
        let dir = project(&[
            ("web/.yarnrc", "yarn-path \"vendor/yarn.js\"\n"),
            ("tools/yarn.js", "inside\n"),
        ]);
        let web = dir.path().join("web");
        std::fs::create_dir_all(web.join("vendor")).unwrap();
        // A link to a file in the project: both the link and the file it leads to are inputs.
        std::os::unix::fs::symlink("../../tools/yarn.js", web.join("vendor/yarn.js")).unwrap();
        assert_eq!(
            yarn_path(dir.path(), "web").unwrap(),
            ["web/vendor/yarn.js", "tools/yarn.js"]
        );
        // A link to a file outside, and a link to a folder outside with the file under it.
        std::fs::remove_file(web.join("vendor/yarn.js")).unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("bin/yarn.js"),
            web.join("vendor/yarn.js"),
        )
        .unwrap();
        let error = yarn_path(dir.path(), "web").unwrap_err().to_string();
        assert!(error.contains("leads out of the project"), "{error}");
        std::fs::remove_file(web.join("vendor/yarn.js")).unwrap();
        std::fs::remove_dir(web.join("vendor")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("bin"), web.join("vendor")).unwrap();
        let error = yarn_path(dir.path(), "web").unwrap_err().to_string();
        assert!(error.contains("leads out of the project"), "{error}");
    }
}
