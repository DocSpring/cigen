//! Which Ruby a job uses: `version:`, else `.ruby-version` or `.tool-versions` in `path` or the
//! nearest folder above it. Both files in one folder are fine when they name the same Ruby (#593:
//! rbenv reads `.ruby-version`, asdf `.tool-versions`); cigen reads `.ruby-version`, as
//! `ruby/setup-ruby` does, and both are inputs. `version:` beside them must name the same Ruby.
//!
//! A version without a patch (`3.4`, `jruby`) hashes as written on GitHub Actions, where
//! `ruby/setup-ruby` picks it from the version list in the commit the module pins, and that commit
//! is in the hash. On CircleCI the job's image decides, so the image's tag must name an exact
//! version (`image::circleci_image_error`): a tag like `3.4` moves to each new patch release
//! under the same text. A nightly build (`head`, `ruby-debug`) changes from day to day under one
//! name, so it's refused rather than hashed as a word, and so is `system`, which names whatever
//! the machine has.
use crate::modules::{in_path, paths, shell};
use anyhow::{Result, bail};
use std::path::Path;

/// The builds `ruby/setup-ruby` treats as nightly (`isHeadVersion`), alone or after an engine
/// (`ruby-head`, `jruby-head`).
const NIGHTLY: &[&str] = &["head", "debug", "mingw", "ucrt", "asan", "asan-release"];

/// Where Ruby's version comes from.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Version {
    /// A version file, relative to the project root, and the version it holds. `also` is the
    /// `.tool-versions` beside a `.ruby-version` when it names the same Ruby: hashed with it
    /// (every version file in `path` and above is an input), never read by setup-ruby.
    File {
        file: String,
        version: String,
        also: Vec<String>,
    },
    /// `version:`, and the version files beside it, which must name the same Ruby: hashed too
    /// (every version file in `path` and above is an input), never read by setup-ruby.
    Given { version: String, files: Vec<String> },
    /// The Ruby the image or runner already has.
    Preinstalled,
}

impl Version {
    /// The version to install, unless it's the preinstalled one.
    pub(super) fn pinned(&self) -> Option<&str> {
        match self {
            Self::File { version, .. } | Self::Given { version, .. } => Some(version),
            Self::Preinstalled => None,
        }
    }

    /// Whether the version comes from a file in `path` itself, which `ruby/setup-ruby` reads
    /// from its working directory.
    pub(super) fn file_in(&self, path: &str) -> bool {
        match self {
            Self::File { file, .. } => {
                let dir = file.rsplit_once('/').map_or(".", |(dir, _)| dir);
                dir == path
            }
            _ => false,
        }
    }

    pub(super) fn resolved(&self) -> serde_json::Value {
        match self {
            Self::File {
                file,
                version,
                also,
            } => {
                let mut resolved = serde_json::json!({ "file": file, "version": version });
                if !also.is_empty() {
                    resolved["also"] = serde_json::json!(also);
                }
                resolved
            }
            Self::Given { version, files } if files.is_empty() => {
                serde_json::json!({ "given": version })
            }
            Self::Given { version, files } => {
                serde_json::json!({ "given": version, "files": files })
            }
            Self::Preinstalled => serde_json::json!("preinstalled"),
        }
    }
}

/// The version for a job whose module has `path` and `version: given`.
pub(super) fn detect(root: &Path, path: &str, given: Option<&str>) -> Result<Version> {
    let version = match given {
        Some("preinstalled") => return Ok(Version::Preinstalled),
        Some(version) => {
            let found = version_files(root, path)?.unwrap_or_default();
            if found
                .iter()
                .any(|(_, pinned)| bare(pinned) != bare(version))
            {
                let pins: Vec<String> = (found.iter())
                    .map(|(file, pinned)| format!("`{file}` pins `{pinned}`"))
                    .collect();
                bail!(
                    "`version: {version}` doesn't match Ruby's version files: {}; make them name the same version (a `ruby-` prefix aside), or remove `version:`",
                    pins.join(", ")
                );
            }
            check(version, "`version:`")?;
            Version::Given {
                version: version.to_string(),
                files: found.into_iter().map(|(file, _)| file).collect(),
            }
        }
        None => match version_files(root, path)? {
            Some(found) => agreed(found)?,
            None => bail!(
                "nothing pins Ruby's version: add `.ruby-version` (such as `3.4.1`) or a `ruby` line in `.tool-versions`, or set `version:` (a version, or `preinstalled` for the image's Ruby)"
            ),
        },
    };
    Ok(version)
}

/// Fails for a version that can't go into a shell command or hashes as a word for a moving build.
fn check(version: &str, source: &str) -> Result<()> {
    if shell::check_token("version", version, "").is_err() {
        bail!(
            "{source} names `{version}`, but a Ruby version can only contain letters, digits and `._+-`, because it goes into a shell command; write a version such as `3.4.1`"
        );
    }
    if version == "preinstalled" {
        bail!(
            "{source} names `preinstalled`, which only the module's `version:` parameter takes; set `version: preinstalled` and remove the version from the file, or write a version such as `3.4.1`"
        );
    }
    if version == "system" {
        bail!(
            "{source} names `system`, which is whatever Ruby the machine has, so cigen can't hash it; pin a version (such as `3.4.1`), or set `version: preinstalled` to use the image's or runner's Ruby"
        );
    }
    let nightly = NIGHTLY
        .iter()
        .any(|build| version == *build || version.ends_with(&format!("-{build}")));
    if nightly {
        bail!(
            "{source} names `{version}`, a nightly build that changes under the same name, so cigen could skip a job that would fail on today's build; pin a release (such as `3.4.1`), and run nightly Ruby in a job without the module"
        );
    }
    Ok(())
}

/// The version files in `path`, else in the nearest folder above that has one, up to the root (the
/// folders whose version files are inputs), and the version each holds: `.ruby-version` first,
/// then a `.tool-versions` with a `ruby` line.
fn version_files(root: &Path, path: &str) -> Result<Option<Vec<(String, String)>>> {
    for dir in paths::dirs_up(path) {
        let mut found = Vec::new();
        let ruby_version = in_path(&dir, ".ruby-version");
        if let Some(text) = crate::tree::read_to_string(root, Path::new(&ruby_version))? {
            let version = text.lines().next().unwrap_or("").trim().to_string();
            if version.is_empty() {
                bail!("`{ruby_version}` is empty; write a Ruby version in it");
            }
            found.push((ruby_version, version));
        }
        let tool_versions = in_path(&dir, ".tool-versions");
        if let Some(text) = crate::tree::read_to_string(root, Path::new(&tool_versions))?
            && let Some(version) = tool_versions_ruby(&text, &tool_versions)?
        {
            found.push((tool_versions, version));
        }
        if !found.is_empty() {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// A version as setup-ruby, rbenv and chruby compare it: trimmed, with a `ruby-` prefix aside
/// (`ruby-3.4.1` is `3.4.1`). Nothing looser: `3.4` isn't `3.4.1`.
fn bare(version: &str) -> &str {
    let version = version.trim();
    version.strip_prefix("ruby-").unwrap_or(version)
}

/// The version `found` names, which must agree: setup-ruby reads `.ruby-version`, the first, and
/// the other is hashed with it.
fn agreed(found: Vec<(String, String)>) -> Result<Version> {
    let mut found = found.into_iter();
    let (file, version) = found.next().expect("version_files finds at least one");
    let mut also = Vec::new();
    for (other, other_version) in found {
        if bare(&other_version) != bare(&version) {
            bail!(
                "`{file}` pins Ruby `{version}` but `{other}` pins `{other_version}`; setup-ruby reads `{file}`, so change the `ruby` line in `{other}` to `ruby {}` (or delete that line)",
                bare(&version)
            );
        }
        also.push(other);
    }
    check(&version, &format!("`{file}`"))?;
    Ok(Version::File {
        file,
        version,
        also,
    })
}

/// The version on `.tool-versions`' `ruby` line. asdf's fallbacks (`ruby 3.4.1 system`) aren't
/// something cigen can install, so more than one version is an error.
fn tool_versions_ruby(text: &str, file: &str) -> Result<Option<String>> {
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        let mut words = line.split_whitespace();
        if words.next() != Some("ruby") {
            continue;
        }
        let versions: Vec<&str> = words.collect();
        return match versions.as_slice() {
            [version] => Ok(Some(version.to_string())),
            [] => {
                bail!("`{file}` has a `ruby` line with no version; add one, such as `ruby 3.4.1`")
            }
            _ => bail!(
                "`{file}` lists more than one Ruby (`{}`); leave one version on its `ruby` line",
                versions.join(" ")
            ),
        };
    }
    Ok(None)
}
