//! Yarn 1's `.yarnrc`, whose `yarn-path` names a Yarn release in the project that Yarn 1 hands
//! the whole command to. Yarn 1 reads `.yarnrc` in the folder it runs in and each folder above
//! it (and in the home folder, outside the project, which no hash can cover), and resolves
//! `yarn-path` from the folder of the `.yarnrc` that names it. The file it names is an input,
//! so a new release there reruns the job. It must be a path inside the project, and a file git
//! tracks: a release fetched at run time would change while the hash stays the same.
use super::custom::resolve;
use crate::modules::in_path;
use anyhow::{Result, bail};
use std::path::Path;

/// The file `yarn-path` names in `dir`'s `.yarnrc`, relative to the project root, if any.
pub fn yarn_path(root: &Path, dir: &str) -> Result<Option<String>> {
    let config = in_path(dir, ".yarnrc");
    let Some(text) = crate::tree::read_to_string(root, Path::new(&config))? else {
        return Ok(None);
    };
    let Some(value) = setting(&text, "yarn-path") else {
        return Ok(None);
    };
    let file = resolve(dir, &value, "yarn-path", &config)?;
    let tracked = crate::pathspec::list_files(root, &format!("/{file}"))?;
    if !tracked
        .iter()
        .any(|found| found.to_string_lossy().replace('\\', "/") == file)
    {
        bail!(
            "`yarn-path {value}` in `{config}` names `{file}`, which git doesn't track, so cigen can't hash the Yarn that runs; commit it, or remove `yarn-path`"
        );
    }
    Ok(Some(file))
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

    #[test]
    fn the_file_is_relative_to_the_yarnrc_and_must_be_in_the_project_and_present() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("web/vendor")).unwrap();
        std::fs::write(
            dir.path().join("web/.yarnrc"),
            "yarn-path \"vendor/yarn.js\"\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("web/vendor/yarn.js"), "one\n").unwrap();
        assert_eq!(
            yarn_path(dir.path(), "web").unwrap().as_deref(),
            Some("web/vendor/yarn.js")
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
}
