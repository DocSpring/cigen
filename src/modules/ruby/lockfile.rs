//! What the lockfile says about gemspecs outside the Gemfile: each `PATH` source (`gemspec`, or
//! `gem 'engine', path: 'engines'`) is a folder whose gemspecs Bundler reads when it installs,
//! found with the source's `glob:` (Bundler's default is `{,*,*/*}.gemspec`, so a gem one folder
//! down counts). A change to one (a new dependency) must rerun the job.
use crate::modules::paths;
use anyhow::{Result, bail};

/// Bundler's glob for a path source's gemspecs (`Bundler::Source::Path::DEFAULT_GLOB`).
const DEFAULT_GLOB: &str = "{,*,*/*}.gemspec";

/// Input patterns, relative to the project root, for the gemspecs of the lockfile's `PATH`
/// sources. A remote is relative to `path`, the Gemfile's folder.
pub(super) fn gemspec_inputs(
    lockfile_text: &str,
    lockfile: &str,
    path: &str,
) -> Result<Vec<String>> {
    let mut sources: Vec<(String, Option<String>)> = Vec::new();
    let mut in_path_section = false;
    for line in lockfile_text.lines() {
        if !line.starts_with(' ') {
            in_path_section = line.trim_end() == "PATH";
            continue;
        }
        if !in_path_section {
            continue;
        }
        if let Some(remote) = line.strip_prefix("  remote: ") {
            sources.push((remote.trim().to_string(), None));
        } else if let Some(glob) = line.strip_prefix("  glob: ")
            && let Some(source) = sources.last_mut()
        {
            source.1 = Some(glob.trim().to_string());
        }
    }
    let mut inputs = Vec::new();
    for (remote, glob) in sources {
        let dir = resolve(path, &remote).ok_or_else(|| {
            anyhow::anyhow!(
                "`{lockfile}` has a path gem at `{remote}`, outside the repository, so cigen can't hash its gemspec; move the gem into the repository"
            )
        })?;
        if dir.contains(['*', '?', '[', '{', '!']) {
            bail!(
                "`{lockfile}` has a path gem at `{dir}`, whose name would read as a pattern in the job's inputs; rename the folder"
            );
        }
        let glob = glob.as_deref().unwrap_or(DEFAULT_GLOB);
        let patterns = expand_braces(glob).ok_or_else(|| {
            anyhow::anyhow!(
                "`{lockfile}` has a path gem at `{remote}` with `glob: {glob}`, which cigen can't read; use a glob without nested braces, or declare its gemspecs in the job's `inputs`"
            )
        })?;
        for pattern in patterns {
            if pattern.starts_with('/') || pattern.split('/').any(|part| part == "..") {
                bail!(
                    "`{lockfile}` has a path gem at `{remote}` with `glob: {glob}`, which reaches outside its folder; declare its gemspecs in the job's `inputs`"
                );
            }
            inputs.push(paths::anchored(&dir, &pattern));
        }
    }
    inputs.sort();
    inputs.dedup();
    Ok(inputs)
}

/// The patterns a glob's braces stand for (`{,*}.gemspec` → `.gemspec`, `*.gemspec`), or `None`
/// for braces cigen can't read (nested, or unclosed).
fn expand_braces(glob: &str) -> Option<Vec<String>> {
    let Some(open) = glob.find('{') else {
        return (!glob.contains('}')).then(|| vec![glob.to_string()]);
    };
    let close = open + glob[open..].find('}')?;
    let inner = &glob[open + 1..close];
    if inner.contains('{') {
        return None;
    }
    let mut patterns = Vec::new();
    for choice in inner.split(',') {
        let rest = format!("{}{choice}{}", &glob[..open], &glob[close + 1..]);
        patterns.extend(expand_braces(&rest)?);
    }
    Some(patterns)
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

    const LOCK: &str = "PATH\n  remote: engines\n  specs:\n    billing (0.1.0)\n\nPATH\n  remote: .\n  specs:\n    app (1.0.0)\n\nGIT\n  remote: https://github.com/example/gem.git\n  revision: abc\n  specs:\n    gem (1.0)\n\nGEM\n  remote: https://rubygems.org/\n  specs:\n    rake (13.2.1)\n";

    #[test]
    fn path_sources_cover_bundlers_default_glob_relative_to_the_gemfile() {
        assert_eq!(
            gemspec_inputs(LOCK, "Gemfile.lock", ".").unwrap(),
            [
                "*/*.gemspec",
                "/*.gemspec",
                "/.gemspec",
                "engines/*.gemspec",
                "engines/*/*.gemspec",
                "engines/.gemspec",
            ]
        );
        let lock = "PATH\n  remote: ../shared\n  specs:\n    shared (1.0)\n";
        assert!(
            gemspec_inputs(lock, "api/Gemfile.lock", "api")
                .unwrap()
                .contains(&"shared/*/*.gemspec".to_string())
        );
    }

    #[test]
    fn a_path_sources_own_glob_is_honoured() {
        let lock = "PATH\n  remote: gems\n  glob: {*,lib/*}/*.gemspec\n  specs:\n    a (1.0)\n";
        assert_eq!(
            gemspec_inputs(lock, "Gemfile.lock", ".").unwrap(),
            ["gems/*/*.gemspec", "gems/lib/*/*.gemspec"]
        );
        for glob in [
            "{a,{b,c}}.gemspec",
            "{a.gemspec",
            "../*.gemspec",
            "/x.gemspec",
        ] {
            let lock = format!("PATH\n  remote: gems\n  glob: {glob}\n  specs:\n    a (1.0)\n");
            assert!(
                gemspec_inputs(&lock, "Gemfile.lock", ".").is_err(),
                "{glob}"
            );
        }
    }

    #[test]
    fn a_path_source_outside_the_repository_is_an_error() {
        for remote in ["../outside", "/opt/gems/foo", "~/gems/foo"] {
            let lock = format!("PATH\n  remote: {remote}\n  specs:\n    foo (1.0)\n");
            let error = gemspec_inputs(&lock, "Gemfile.lock", ".")
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("outside the repository"),
                "{remote}: {error}"
            );
        }
    }
}
