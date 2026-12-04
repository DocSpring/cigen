//! What the lockfile says about files outside the Gemfile: each `PATH` source (`gem 'engine',
//! path: 'engines/engine'`) is a folder whose gemspec Bundler reads when it installs, so a change
//! to that gemspec (a new dependency) must rerun the job.
use anyhow::{Result, bail};

/// The folders, relative to the project root, of the lockfile's `PATH` sources. A remote is
/// relative to `path`, the Gemfile's folder; `path` itself is left out, because its gemspecs are
/// already inputs.
pub(super) fn path_sources(lockfile_text: &str, lockfile: &str, path: &str) -> Result<Vec<String>> {
    let mut dirs = Vec::new();
    let mut in_path_section = false;
    for line in lockfile_text.lines() {
        if !line.starts_with(' ') {
            in_path_section = line.trim_end() == "PATH";
            continue;
        }
        let Some(remote) = line.strip_prefix("  remote: ") else {
            continue;
        };
        if !in_path_section {
            continue;
        }
        let remote = remote.trim();
        let dir = resolve(path, remote).ok_or_else(|| {
            anyhow::anyhow!(
                "`{lockfile}` has a path gem at `{remote}`, outside the repository, so cigen can't hash its gemspec; move the gem into the repository"
            )
        })?;
        if dir != path {
            dirs.push(dir);
        }
    }
    dirs.sort();
    dirs.dedup();
    for dir in &dirs {
        if dir.contains(['*', '?', '[', '{', '!']) {
            bail!(
                "`{lockfile}` has a path gem at `{dir}`, whose name would read as a pattern in the job's inputs; rename the folder"
            );
        }
    }
    Ok(dirs)
}

/// `remote` joined to `path`, with `.` and `..` resolved, or `None` if it leaves the root or is
/// absolute.
fn resolve(path: &str, remote: &str) -> Option<String> {
    if remote.starts_with('/') || remote.starts_with('~') {
        return None;
    }
    let mut parts: Vec<&str> = if path == "." {
        Vec::new()
    } else {
        path.split('/').collect()
    };
    for part in remote.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = "PATH\n  remote: engines/billing\n  specs:\n    billing (0.1.0)\n\nPATH\n  remote: .\n  specs:\n    app (1.0.0)\n\nGIT\n  remote: https://github.com/example/gem.git\n  revision: abc\n  specs:\n    gem (1.0)\n\nGEM\n  remote: https://rubygems.org/\n  specs:\n    rake (13.2.1)\n";

    #[test]
    fn path_sources_are_found_relative_to_the_gemfile() {
        assert_eq!(
            path_sources(LOCK, "Gemfile.lock", ".").unwrap(),
            ["engines/billing"]
        );
        let lock = "PATH\n  remote: ../shared\n  specs:\n    shared (1.0)\n";
        assert_eq!(
            path_sources(lock, "api/Gemfile.lock", "api").unwrap(),
            ["shared"]
        );
        assert_eq!(
            path_sources(LOCK, "api/Gemfile.lock", "api").unwrap(),
            ["api/engines/billing"]
        );
    }

    #[test]
    fn a_path_source_outside_the_repository_is_an_error() {
        for remote in ["../outside", "/opt/gems/foo", "~/gems/foo"] {
            let lock = format!("PATH\n  remote: {remote}\n  specs:\n    foo (1.0)\n");
            let error = path_sources(&lock, "Gemfile.lock", ".")
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("outside the repository"),
                "{remote}: {error}"
            );
        }
    }
}
