//! Which Go a job uses: `version:`, else `.go-version` in `path` or the nearest folder above it
//! (its first line that isn't a comment), else the manifest the go command reads:
//! `go.work` in workspace mode, else `go.mod`. In that manifest the `toolchain` line wins over the
//! `go` line, as setup-go reads them.
//!
//! The go command reads only the manifest, and setup-go sets `GOTOOLCHAIN=local`, so the Go it
//! installs must be at least the manifest's `go` line: a version below it is an error here
//! rather than a failed build. `.go-version` wins when there is one because it names the Go to
//! build with, while the `go` line names the oldest Go that may build the module.
//!
//! A line (`1.22`) floats: the hash resolves it to the newest release it takes in
//! (`crate::hashing::floating`), so a new release reruns the job.
use super::gomod::Manifest;
use crate::hashing::floating::check_go_version;
use crate::modules::{in_path, paths};
use anyhow::{Result, bail};
use std::path::Path;

/// Where Go's version comes from, and the version as written.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Version {
    /// `version:`, or the line or file it was read from.
    pub source: String,
    pub spec: String,
    /// The file it was read from, relative to the project root, which setup-go can read itself
    /// (`go-version-file`).
    pub file: Option<String>,
}

/// The Go version for the module in `path`. `manifest` is the one the go command reads there
/// (`go.work` in workspace mode, else `go.mod`), with its path.
pub(super) fn go(
    root: &Path,
    path: &str,
    given: Option<&str>,
    manifest: Option<(&str, &Manifest)>,
) -> Result<Version> {
    let version = match given {
        Some(spec) => Version {
            source: "`version:`".to_string(),
            spec: spec.trim().to_string(),
            file: None,
        },
        None => match version_file(root, path)? {
            Some(version) => version,
            None => from_manifest(path, manifest)?,
        },
    };
    if let Err(error) = check_go_version(&version.spec) {
        bail!("{}: {error:#}", version.source);
    }
    if let Some((file, manifest)) = manifest
        && version.file.as_deref() != Some(file)
        && let Some(go) = &manifest.go
    {
        at_least(&version, file, go)?;
    }
    Ok(version)
}

/// The first line of `.go-version` in `path`, else the nearest folder above it.
fn version_file(root: &Path, path: &str) -> Result<Option<Version>> {
    for dir in paths::dirs_up(path) {
        let file = in_path(&dir, ".go-version");
        let Some(text) = crate::tree::read_to_string(root, Path::new(&file))? else {
            continue;
        };
        let spec = text
            .lines()
            .map(|line| line.split('#').next().unwrap_or("").trim())
            .find(|line| !line.is_empty());
        let Some(spec) = spec else {
            bail!("`{file}` is empty; write a Go version in it, such as `1.23.4`");
        };
        if spec.starts_with("go") {
            bail!("`{file}` says `{spec}`; write the version without `go`, such as `1.23.4`");
        }
        // setup-go reads the whole file as the version (trimmed), so it gets the file only when
        // that's all the file says; otherwise it gets the version as written.
        let whole = text.trim() == spec;
        return Ok(Some(Version {
            source: format!("`{file}`"),
            spec: spec.to_string(),
            file: whole.then_some(file),
        }));
    }
    Ok(None)
}

/// The manifest's `toolchain` line, else its `go` line.
fn from_manifest(path: &str, manifest: Option<(&str, &Manifest)>) -> Result<Version> {
    let Some((file, manifest)) = manifest else {
        bail!(
            "nothing pins Go's version: there's no `{}`; commit it, set `path:` to the module's directory, or set `version:`",
            in_path(path, "go.mod")
        );
    };
    if let Some(toolchain) = &manifest.toolchain {
        let spec = toolchain.strip_prefix("go").unwrap_or("");
        if !matches!(crate::hashing::floating::go_spec(spec), Ok(None)) {
            bail!(
                "`toolchain {toolchain}` in `{file}` isn't a Go release cigen can resolve; name a release (`toolchain go1.23.4`), or set `version:`"
            );
        }
        return Ok(Version {
            source: format!("`toolchain` in `{file}`"),
            spec: spec.to_string(),
            file: Some(file.to_string()),
        });
    }
    match &manifest.go {
        Some(go) => Ok(Version {
            source: format!("the `go` line in `{file}`"),
            spec: go.clone(),
            file: Some(file.to_string()),
        }),
        None => bail!(
            "nothing pins Go's version: `{file}` has no `go` line; add one (`go 1.23.0`, as `go mod edit -go=1.23.0` writes), add a `.go-version`, or set `version:`"
        ),
    }
}

/// Fails if every release `version` takes in is older than the manifest's `go` line, which the
/// go command refuses to build with under setup-go's `GOTOOLCHAIN=local`.
fn at_least(version: &Version, file: &str, go: &str) -> Result<()> {
    let numbers = |text: &str| -> Option<Vec<u64>> {
        let text = text.strip_suffix(".x").unwrap_or(text);
        text.split('.').map(|part| part.parse().ok()).collect()
    };
    // A prerelease `go` line (`1.21rc1`) isn't compared; the version check refuses it anyway.
    let (Some(spec), Some(mut minimum)) = (numbers(&version.spec), numbers(go)) else {
        return Ok(());
    };
    minimum.resize(3, 0);
    // A line takes in releases up to its end, so only its own numbers are compared.
    if spec.as_slice() < &minimum[..spec.len().min(3)] {
        bail!(
            "{} says Go {}, older than the `go {go}` line in `{file}`: setup-go sets `GOTOOLCHAIN=local`, so the go command would refuse to build; name Go {go} or newer",
            version.source,
            version.spec
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::gomod::parse;
    use super::*;

    fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let full = dir.path().join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, text).unwrap();
        }
        dir
    }

    fn version(files: &[(&str, &str)], given: Option<&str>, gomod: &str) -> Result<Version> {
        let dir = project(files);
        let manifest = parse(gomod);
        go(dir.path(), ".", given, Some(("go.mod", &manifest)))
    }

    #[test]
    fn the_toolchain_line_wins_over_the_go_line() {
        let found = version(&[], None, "go 1.22\ntoolchain go1.23.1\n").unwrap();
        assert_eq!(found.spec, "1.23.1");
        assert_eq!(found.source, "`toolchain` in `go.mod`");
        assert_eq!(found.file.as_deref(), Some("go.mod"));
    }

    #[test]
    fn the_go_line_floats_without_a_patch_and_names_a_release_with_one() {
        assert_eq!(version(&[], None, "go 1.22\n").unwrap().spec, "1.22");
        assert_eq!(version(&[], None, "go 1.22.3\n").unwrap().spec, "1.22.3");
        assert_eq!(
            crate::hashing::floating::go_spec("1.22").unwrap(),
            Some(vec![1, 22])
        );
        assert_eq!(crate::hashing::floating::go_spec("1.22.3").unwrap(), None);
    }

    #[test]
    fn a_go_version_file_wins_over_go_mod() {
        let found = version(
            &[(".go-version", "# pinned\n1.23.4\n")],
            None,
            "go 1.23.0\ntoolchain go1.23.1\n",
        )
        .unwrap();
        assert_eq!(found.spec, "1.23.4");
        // setup-go would read the comment as part of the version: it gets the version instead.
        assert_eq!(found.file, None);
        let found = version(&[(".go-version", " 1.23.4\n")], None, "go 1.23.0\n").unwrap();
        assert_eq!(found.file.as_deref(), Some(".go-version"));
    }

    #[test]
    fn the_version_parameter_wins_over_everything() {
        let found = version(&[(".go-version", "1.23.4\n")], Some("1.24"), "go 1.23.0\n").unwrap();
        assert_eq!((found.spec.as_str(), found.file), ("1.24", None));
    }

    #[test]
    fn a_version_below_the_go_line_is_an_error() {
        let error = version(&[(".go-version", "1.22.9\n")], None, "go 1.23.0\n")
            .unwrap_err()
            .to_string();
        assert!(error.contains("older than the `go 1.23.0` line"), "{error}");
        assert!(version(&[], Some("1.22"), "go 1.23.0\n").is_err());
        // A line that reaches the `go` line may resolve to a release new enough.
        assert!(version(&[], Some("1.23"), "go 1.23.4\n").is_ok());
        assert!(version(&[], Some("1.24.0"), "go 1.23\n").is_ok());
    }

    #[test]
    fn unreadable_versions_are_errors() {
        assert!(version(&[(".go-version", "go1.23.4\n")], None, "go 1.23.0\n").is_err());
        assert!(version(&[(".go-version", "\n# nothing\n")], None, "go 1.23.0\n").is_err());
        assert!(version(&[], None, "go 1.21rc1\n").is_err());
        assert!(version(&[], None, "go 1.22\ntoolchain go1.23\n").is_err());
        assert!(version(&[], None, "module x\n").is_err());
        let dir = project(&[]);
        assert!(go(dir.path(), ".", None, None).is_err());
    }

    #[test]
    fn a_go_version_file_above_path_counts() {
        let dir = project(&[(".go-version", "1.23.4\n"), ("api/go.mod", "go 1.23.0\n")]);
        let manifest = parse("go 1.23.0\n");
        let found = go(dir.path(), "api", None, Some(("api/go.mod", &manifest))).unwrap();
        assert_eq!(found.file.as_deref(), Some(".go-version"));
    }
}
