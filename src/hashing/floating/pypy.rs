//! PyPy versions in the `python` module (#783): `pypy3.11` (or `pypy-3.11`), the newest PyPy
//! release for Python 3.11, from PyPy's own release list, the one `actions/setup-python` installs
//! PyPy from. It resolves to the name setup-python installs it by: `pypy3.11-v7.3.20`. That name
//! is exact as written, and doesn't float.
//!
//! The newest release is the one with the newest PyPy version, so a new PyPy release reruns the
//! job, as a new CPython release reruns a job on `3.12`.

use super::{Resolution, Source, TIMEOUT, fetch, fixed, unresolved};
use anyhow::{Context, Result, bail};
use pep440_rs::Version;
use std::str::FromStr;
use std::sync::OnceLock;

const VAR: &str = "CIGEN_PYPY_VERSIONS_URL";
const URL: &str = "https://downloads.python.org/pypy";
const FILE: &str = "versions.json";

/// What follows `pypy`: the Python version it takes in, and the PyPy release when it names one.
#[derive(Debug, PartialEq)]
struct Spec {
    python: Vec<u64>,
    pypy: Option<String>,
}

fn numbers(text: &str) -> Option<Vec<u64>> {
    let parts: Option<Vec<u64>> = text.split('.').map(|part| part.parse().ok()).collect();
    parts.filter(|parts| !parts.is_empty())
}

fn parse(rest: &str) -> Result<Spec> {
    let (python, pypy) = match rest.split_once("-v") {
        Some((python, pypy)) => (python, Some(pypy)),
        None => (rest, None),
    };
    let Some(python) = numbers(python).filter(|python| python.len() <= 2) else {
        bail!(
            "PyPy `pypy{rest}` isn't a version cigen can resolve; use `pypy` and a Python version, such as `pypy3.11`, or a release, such as `pypy3.11-v7.3.20`"
        );
    };
    if let Some(pypy) = pypy
        && numbers(pypy).is_none_or(|numbers| numbers.len() != 3)
    {
        bail!("PyPy `pypy{rest}` names the PyPy release `{pypy}`; write it as `v7.3.20`");
    }
    Ok(Spec {
        python,
        pypy: pypy.map(str::to_string),
    })
}

/// Fails for a PyPy version cigen can't resolve, when loading the module.
pub(super) fn check(rest: &str) -> Result<()> {
    parse(rest).map(|_| ())
}

/// One release in PyPy's list.
#[derive(Debug, Clone, PartialEq)]
struct Release {
    pypy: Version,
    python: Version,
}

impl Release {
    /// The name setup-python installs it by.
    fn name(&self) -> String {
        let python = self.python.release();
        let minor = python.get(1).copied().unwrap_or_default();
        format!("pypy{}.{minor}-v{}", python[0], self.pypy)
    }
}

/// The stable releases in PyPy's `versions.json`.
fn releases(text: &str) -> Result<Vec<Release>> {
    #[derive(serde::Deserialize)]
    struct Entry {
        pypy_version: String,
        python_version: String,
        #[serde(default)]
        stable: bool,
    }
    let entries: Vec<Entry> =
        serde_json::from_str(text).context("PyPy's release list isn't the JSON expected")?;
    Ok(entries
        .iter()
        .filter(|entry| entry.stable)
        .filter_map(|entry| {
            Some(Release {
                pypy: Version::from_str(&entry.pypy_version).ok()?,
                python: Version::from_str(&entry.python_version).ok()?,
            })
        })
        .filter(|release| release.pypy.is_stable() && release.python.release().len() >= 2)
        .collect())
}

/// The newest PyPy release for the Python version `python` takes in.
fn newest<'a>(releases: &'a [Release], python: &[u64]) -> Option<&'a Release> {
    releases
        .iter()
        .filter(|release| release.python.release().starts_with(python))
        .max_by(|a, b| (&a.pypy, &a.python).cmp(&(&b.pypy, &b.python)))
}

/// `rest` (what follows `pypy` in `spec`) resolved: an exact release to itself, else the newest
/// release from the list, or the one the planner resolved it to.
pub(super) fn resolve(name: &str, key: &str, rest: &str, source: &Source) -> Resolution {
    let spec = match parse(rest) {
        Ok(spec) => spec,
        Err(error) => return unresolved(name, &format!("{error:#}")),
    };
    if let Some(pypy) = &spec.pypy {
        let python: Vec<String> = spec.python.iter().map(u64::to_string).collect();
        let release = format!("pypy{}-v{pypy}", python.join("."));
        return Resolution {
            value: release.clone(),
            described: format!("{name}, an exact release"),
            release: Some(release),
        };
    }
    match source {
        Source::Live => {}
        Source::AsOf { .. } | Source::Fixed { .. } => return fixed(name),
    }
    if let Some(planned) =
        super::planned_node_release(key).filter(|planned| planned.starts_with("pypy"))
    {
        return Resolution {
            value: planned.clone(),
            described: format!("{name} ({planned}, as the planner resolved it)"),
            release: Some(planned),
        };
    }
    match live().map(|releases| newest(releases, &spec.python)) {
        Ok(Some(release)) => {
            let release = release.name();
            Resolution {
                value: release.clone(),
                described: format!("{name} ({release}, the newest PyPy release it takes in)"),
                release: Some(release),
            }
        }
        Ok(None) => unresolved(name, "no PyPy release satisfies it"),
        Err(error) => unresolved(name, error),
    }
}

/// PyPy's releases, fetched once per process.
fn live() -> std::result::Result<&'static [Release], &'static str> {
    static LIST: OnceLock<std::result::Result<Vec<Release>, String>> = OnceLock::new();
    LIST.get_or_init(|| {
        let text = fetch(VAR, URL, FILE, TIMEOUT).map_err(|error| format!("{error:#}"))?;
        let releases = releases(&text).map_err(|error| format!("{error:#}"))?;
        if releases.is_empty() {
            return Err("PyPy's release list lists no stable releases".to_string());
        }
        Ok(releases)
    })
    .as_ref()
    .map(Vec::as_slice)
    .map_err(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"[
        {"pypy_version": "nightly", "python_version": "3.11", "stable": false},
        {"pypy_version": "7.3.20", "python_version": "3.11.13", "stable": true},
        {"pypy_version": "7.3.20", "python_version": "3.10.16", "stable": true},
        {"pypy_version": "7.3.19", "python_version": "3.11.11", "stable": true},
        {"pypy_version": "7.3.21rc1", "python_version": "3.11.13", "stable": false}
    ]"#;

    #[test]
    fn the_newest_pypy_release_for_a_python_version() {
        let list = releases(LIST).unwrap();
        assert_eq!(list.len(), 3);
        let name = |python: &[u64]| newest(&list, python).map(Release::name);
        assert_eq!(name(&[3, 11]).unwrap(), "pypy3.11-v7.3.20");
        assert_eq!(name(&[3, 10]).unwrap(), "pypy3.10-v7.3.20");
        assert_eq!(name(&[3]).unwrap(), "pypy3.11-v7.3.20");
        assert_eq!(name(&[3, 9]), None);
    }

    #[test]
    fn versions_cigen_reads_and_refuses() {
        assert_eq!(
            parse("3.11").unwrap(),
            Spec {
                python: vec![3, 11],
                pypy: None
            }
        );
        assert_eq!(
            parse("3.11-v7.3.20").unwrap().pypy.as_deref(),
            Some("7.3.20")
        );
        for rest in ["", "3.11.13", "3.x", "3.11-v7.3", "3.11-nightly", ">=3.10"] {
            assert!(parse(rest).is_err(), "{rest}");
        }
    }
}
