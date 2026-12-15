//! Loose versions in Python's world, for Python itself and for uv: `3.12` (the newest 3.12.x),
//! `0.13.x`, `latest`, a PEP 440 specifier (`requires-python`'s `>=3.12`, uv's
//! `required-version`'s `>=0.5,<0.6`), or an exact release (`3.12.8`), which doesn't float.

use anyhow::{Result, bail};
use pep440_rs::{Version, VersionSpecifiers};
use std::str::FromStr;

/// What a loose version takes in.
#[derive(Debug, Clone, PartialEq)]
pub enum PySpec {
    /// `latest`: the newest stable release (uv only).
    Latest,
    /// `3`, `3.12`, `0.13.x`: every release whose numbers start with these.
    Prefix(Vec<u64>),
    /// `>=3.12`, `==3.12.*`, `~=3.12`: every release the specifiers take in.
    Specifiers(VersionSpecifiers),
}

impl PySpec {
    /// Whether `version`, a stable release, is one this takes in.
    pub fn takes(&self, version: &Version) -> bool {
        match self {
            Self::Latest => true,
            Self::Prefix(prefix) => version.release().starts_with(prefix),
            Self::Specifiers(specifiers) => specifiers.contains(version),
        }
    }
}

/// What `spec` takes in, or `None` if it names one release (`3.12.8`). `what` names the tool in
/// errors (`Python`, `uv`); `latest` is a word only uv takes.
pub fn parse(spec: &str, what: &str, latest: bool) -> Result<Option<PySpec>> {
    let spec = spec.trim();
    if latest && spec == "latest" {
        return Ok(Some(PySpec::Latest));
    }
    let numbers = spec.strip_suffix(".x").unwrap_or(spec);
    let parts: Vec<&str> = numbers.split('.').collect();
    if !parts.is_empty()
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
    {
        let release: Vec<u64> = parts.iter().filter_map(|part| part.parse().ok()).collect();
        if release.len() != parts.len() {
            bail!("{what} `{spec}` has a number too large to be a version");
        }
        // `3.12.8` names one release; `3.12.8.x` is a prefix nobody writes, but it's harmless.
        if release.len() >= 3 && numbers == spec {
            return Ok(None);
        }
        return Ok(Some(PySpec::Prefix(release)));
    }
    if spec.starts_with(['<', '>', '=', '!', '~']) {
        let specifiers = VersionSpecifiers::from_str(spec).map_err(|error| {
            anyhow::anyhow!("{what} `{spec}` isn't a PEP 440 version specifier ({error})")
        })?;
        if specifiers.iter().any(|one| one.any_prerelease()) {
            bail!(
                "{what} `{spec}` names a prerelease, which cigen doesn't resolve; name a release (such as `3.12`)"
            );
        }
        return Ok(Some(PySpec::Specifiers(specifiers)));
    }
    let forms = if latest {
        "`latest`, a version (`0.13.13`, `0.13.x`) or a PEP 440 specifier (`>=0.13`)"
    } else {
        "a version (`3.12`, `3.12.8`) or a PEP 440 specifier (`>=3.12`)"
    };
    bail!("{what} `{spec}` isn't a version cigen can resolve; use {forms}")
}

/// `text` as a release or a prerelease (`3.15.0-alpha.5`, `3.15.0a5`), or `None`.
pub fn version(text: &str) -> Option<Version> {
    let version = Version::from_str(text.trim().trim_start_matches('v')).ok()?;
    (!version.is_local()).then_some(version)
}

/// `text` as a stable release (`3.12.8`), or `None` for a prerelease or something else.
pub fn stable(text: &str) -> Option<Version> {
    let version = Version::from_str(text.trim().trim_start_matches('v')).ok()?;
    (version.is_stable() && !version.is_local()).then_some(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn takes(spec: &str, version: &str) -> bool {
        parse(spec, "Python", false)
            .unwrap()
            .unwrap()
            .takes(&stable(version).unwrap())
    }

    #[test]
    fn prefixes_take_their_releases() {
        assert!(takes("3.12", "3.12.8"));
        assert!(!takes("3.12", "3.13.0"));
        assert!(!takes("3.1", "3.12.0"));
        assert!(takes("3", "3.13.1"));
    }

    #[test]
    fn specifiers_take_what_pep_440_says() {
        assert!(takes(">=3.12", "3.13.1"));
        assert!(!takes(">=3.12", "3.11.9"));
        assert!(takes("==3.12.*", "3.12.8"));
        assert!(!takes("==3.12.*", "3.13.0"));
        assert!(takes("~=3.12", "3.13.0"));
        assert!(takes(">=3.10,<3.13", "3.12.8"));
        assert!(!takes(">=3.10,<3.13", "3.13.0"));
    }

    #[test]
    fn an_exact_release_doesnt_float() {
        assert_eq!(parse("3.12.8", "Python", false).unwrap(), None);
        assert_eq!(
            parse("0.13.x", "uv", true).unwrap(),
            Some(PySpec::Prefix(vec![0, 13]))
        );
        assert_eq!(parse("latest", "uv", true).unwrap(), Some(PySpec::Latest));
    }

    #[test]
    fn other_words_are_refused() {
        for spec in ["latest", "pypy3.10", "3.13t", "3.14-dev", "", "3..1"] {
            assert!(parse(spec, "Python", false).is_err(), "{spec}");
        }
        assert!(parse(">=3.14a1", "Python", false).is_err());
    }

    #[test]
    fn prereleases_arent_stable() {
        assert!(stable("3.16.0-alpha.2").is_none());
        assert!(stable("3.15.0rc3").is_none());
        assert_eq!(stable("3.12.8").unwrap().release(), &[3, 12, 8]);
    }
}
