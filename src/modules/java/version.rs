//! Which Java a job uses, and from which distribution: `version:`, else the version files in
//! `path` or the nearest folder above that has one: `.java-version`, `.tool-versions` (its
//! `java` line) and `.sdkmanrc` (its `java=` line), the three files `actions/setup-java` reads.
//! Files in one folder must name the same version, and so must `version:` beside them. An asdf
//! vendor (`java temurin-21.0.5+11`) or an SDKMAN suffix (`java=21.0.5-tem`) names the
//! distribution, which must match `distribution:` when that's set.
//!
//! cigen hands setup-java the version itself, never the file, so the version the hash covers is
//! the one installed. A Temurin version that isn't a whole release (`21`, `21.0`, `21.0.5`)
//! floats: the hash resolves it to the newest release it takes in
//! (`crate::hashing::floating::java`). Other distributions have no release list cigen reads, so
//! they need at least `major.minor.patch`, hashed as written.
use super::distributions::{DISTRIBUTIONS, SDKMAN, asdf};
use crate::modules::{in_path, paths, shell};
use anyhow::{Result, bail};
use std::path::Path;

/// The distribution cigen resolves loose versions for, and the default.
pub(super) const TEMURIN: &str = "temurin";

/// The Java a job installs.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Java {
    /// `version:`, or the file it was read from.
    pub source: String,
    pub spec: String,
    pub distribution: String,
    /// The version files that agree with it, relative to the project root.
    pub files: Vec<String>,
}

impl Java {
    /// Whether the hash resolves the version to a release (a loose Temurin version).
    pub(super) fn floats(&self) -> bool {
        self.distribution == TEMURIN && !self.spec.contains('+')
    }
}

/// One version file's say: its version and the distribution it names, if any.
struct Found {
    file: String,
    version: String,
    distribution: Option<String>,
}

/// The Java for the module in `path`.
pub(super) fn detect(
    root: &Path,
    path: &str,
    given: Option<&str>,
    distribution: Option<&str>,
) -> Result<Java> {
    if let Some(name) = distribution
        && !DISTRIBUTIONS.contains(&name)
    {
        bail!(
            "`distribution: {name}` isn't one setup-java installs; use one of {}",
            DISTRIBUTIONS.join(", ")
        );
    }
    let found = version_files(root, path)?;
    for pair in found.windows(2) {
        if pair[0].version != pair[1].version {
            bail!(
                "`{}` pins Java `{}` but `{}` pins `{}`; make them name the same version",
                pair[0].file,
                pair[0].version,
                pair[1].file,
                pair[1].version
            );
        }
    }
    let named: Vec<&Found> = found.iter().filter(|f| f.distribution.is_some()).collect();
    for one in &named {
        let says = one.distribution.as_deref().unwrap_or_default();
        let other = distribution.or(named[0].distribution.as_deref());
        if Some(says) != other {
            let against = match distribution {
                Some(name) => format!("`distribution: {name}`"),
                None => format!("`{}` (`{}`)", named[0].file, other.unwrap_or_default()),
            };
            bail!(
                "`{}` names the distribution `{says}`, which doesn't match {against}; make them agree",
                one.file
            );
        }
    }
    let distribution = distribution
        .or(named.first().and_then(|f| f.distribution.as_deref()))
        .unwrap_or(TEMURIN)
        .to_string();
    let files: Vec<String> = found.iter().map(|f| f.file.clone()).collect();
    let (source, spec) = match (given, found.first()) {
        (Some(version), _) => {
            if let Some(file) = found.iter().find(|f| f.version != version.trim()) {
                bail!(
                    "`version: {version}` doesn't match `{}`, which pins `{}`; make them name the same version, or remove `version:`",
                    file.file,
                    file.version
                );
            }
            ("`version:`".to_string(), version.trim().to_string())
        }
        (None, Some(first)) => (format!("`{}`", first.file), first.version.clone()),
        (None, None) => bail!(
            "nothing pins Java's version: add `.java-version` (such as `21`), a `java` line in `.tool-versions` or `.sdkmanrc`, or set `version:`"
        ),
    };
    check(&spec, &distribution).map_err(|error| anyhow::anyhow!("{source}: {error:#}"))?;
    Ok(Java {
        source,
        spec,
        distribution,
        files,
    })
}

/// Fails for a version cigen can't install and hash.
pub(super) fn check(spec: &str, distribution: &str) -> Result<()> {
    if shell::check_token("version", spec, "").is_err() {
        bail!(
            "Java `{spec}` can only contain letters, digits and `._+-`; write a version such as `21`"
        );
    }
    let (numbers, build) = match spec.split_once('+') {
        Some((numbers, build)) => (numbers, Some(build)),
        None => (spec, None),
    };
    let parts: Vec<&str> = numbers.split('.').collect();
    let numeric = parts
        .iter()
        .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()));
    if !numeric || build == Some("") || (build.is_none() && parts.len() > 3) {
        bail!(
            "Java `{spec}` isn't a version cigen can hash: write a feature release (`21`), a line (`21.0`, `21.0.5`) or a release with its build (`21.0.5+11`); ranges, `latest` and early-access builds float where cigen can't see"
        );
    }
    if let Some(feature) = spec.strip_prefix("1.") {
        bail!("Java `{spec}` is the old notation; write `{feature}`");
    }
    if build.is_some() && parts.len() < 3 {
        bail!(
            "Java `{spec}` has a build but no `major.minor.patch`; write a release such as `21.0.5+11`"
        );
    }
    if distribution != TEMURIN && build.is_none() && parts.len() < 3 {
        bail!(
            "Java `{spec}` floats, and cigen resolves loose versions only for `temurin`; for `{distribution}`, pin a release such as `21.0.5`"
        );
    }
    Ok(())
}

/// The version files in `path`, else in the nearest folder above that has one.
fn version_files(root: &Path, path: &str) -> Result<Vec<Found>> {
    for dir in paths::dirs_up(path) {
        let mut found = Vec::new();
        for (name, read) in [
            (
                ".java-version",
                java_version as fn(&str, &str) -> Result<Option<Found>>,
            ),
            (".tool-versions", tool_versions),
            (".sdkmanrc", sdkmanrc),
        ] {
            let file = in_path(&dir, name);
            if let Some(text) = crate::tree::read_to_string(root, Path::new(&file))?
                && let Some(one) = read(&text, &file)?
            {
                found.push(one);
            }
        }
        if !found.is_empty() {
            return Ok(found);
        }
    }
    Ok(Vec::new())
}

fn java_version(text: &str, file: &str) -> Result<Option<Found>> {
    let Some(version) = text.split_whitespace().next() else {
        bail!("`{file}` is empty; write a Java version in it, such as `21`");
    };
    Ok(Some(Found {
        file: file.to_string(),
        version: version.to_string(),
        distribution: None,
    }))
}

/// `.tool-versions`' `java` line: `java 21`, or `java temurin-21.0.5+11.0.LTS`.
fn tool_versions(text: &str, file: &str) -> Result<Option<Found>> {
    for line in text.lines() {
        let mut words = line.split('#').next().unwrap_or("").split_whitespace();
        if words.next() != Some("java") {
            continue;
        }
        let versions: Vec<&str> = words.collect();
        let [value] = versions.as_slice() else {
            bail!("`{file}`'s `java` line must name one version, such as `java temurin-21.0.5+11`");
        };
        let (vendor, version) = match value.find(|c: char| c.is_ascii_digit()) {
            Some(0) => (None, *value),
            Some(at) if value[..at].ends_with('-') => (Some(&value[..at - 1]), &value[at..]),
            _ => bail!("`{file}`'s `java {value}` names no version cigen can read"),
        };
        let distribution = match vendor {
            None => None,
            Some(vendor) => Some(asdf(vendor).ok_or_else(|| {
                anyhow::anyhow!(
                    "`{file}` names the asdf vendor `{vendor}`, which setup-java doesn't install"
                )
            })?),
        };
        return Ok(Some(Found {
            file: file.to_string(),
            version: version.to_string(),
            distribution,
        }));
    }
    Ok(None)
}

/// `.sdkmanrc`'s `java=` line: `java=21.0.5-tem`.
fn sdkmanrc(text: &str, file: &str) -> Result<Option<Found>> {
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "java" {
            continue;
        }
        let value = value.trim();
        let (version, identifier) = match value.split_once('-') {
            Some((version, identifier)) => (version, Some(identifier)),
            None => (value, None),
        };
        let distribution = match identifier {
            None => None,
            Some(identifier) => Some(
                SDKMAN
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(identifier))
                    .map(|(_, distribution)| distribution.to_string())
                    .ok_or_else(|| {
                        anyhow::anyhow!("`{file}` names the SDKMAN identifier `{identifier}`, which setup-java doesn't map to a distribution")
                    })?,
            ),
        };
        return Ok(Some(Found {
            file: file.to_string(),
            version: version.to_string(),
            distribution,
        }));
    }
    Ok(None)
}
