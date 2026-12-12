//! Packages `npx`, `npm exec` and `bunx` run (#715). Each runs the project's installed copy of a
//! package when there is one, at the version the lockfile holds, and fetches the registry's
//! current version otherwise. So a step that runs one is placed only when a `package.json` it
//! may run under declares the package: in a directory the step runs in, or one above it up to
//! the root. Anything else makes the job always run.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

/// Programs named apart from the package that installs them (`npx tsc` runs typescript's).
/// Every other program counts as its package's name, or a bin `package-lock.json` lists.
const BINS: &[(&str, &[&str])] = &[
    ("tsc", &["typescript"]),
    ("tsserver", &["typescript"]),
    ("playwright", &["@playwright/test", "playwright"]),
    ("ng", &["@angular/cli"]),
    ("changeset", &["@changesets/cli"]),
    ("cdk", &["aws-cdk"]),
    ("svelte-kit", &["@sveltejs/kit"]),
];

/// The dependency lists of a `package.json` whose packages get installed.
const DEPENDENCIES: &[&str] = &["dependencies", "devDependencies", "optionalDependencies"];

/// Why a step that runs `packages` in `dirs` (relative to `root`) is refused, when one isn't
/// declared where the step runs.
pub(super) fn undeclared<'a>(
    root: &Path,
    dirs: impl IntoIterator<Item = &'a String>,
    packages: &[String],
) -> Option<String> {
    if packages.is_empty() {
        return None;
    }
    let declared = declared(root, dirs);
    let missing = packages.iter().find(|package| {
        let names = BINS
            .iter()
            .find(|(bin, _)| bin == package)
            .map_or(&[][..], |(_, names)| *names);
        !declared.contains(package.as_str()) && !names.iter().any(|name| declared.contains(*name))
    })?;
    Some(format!(
        "{} (`{missing}`, which no `package.json` where the step runs declares)",
        crate::inputs::paths::package_download()
    ))
}

/// The packages and `package-lock.json` bins declared in each of `dirs` and every directory
/// above one, up to the root.
fn declared<'a>(root: &Path, dirs: impl IntoIterator<Item = &'a String>) -> BTreeSet<String> {
    let mut chain = BTreeSet::new();
    for dir in dirs {
        let mut dir = dir.trim_matches('/');
        loop {
            chain.insert(dir.to_string());
            match dir.rfind('/') {
                Some(at) => dir = &dir[..at],
                None if !dir.is_empty() => dir = "",
                None => break,
            }
        }
    }
    let mut names = BTreeSet::new();
    for dir in chain {
        let file = |name: &str| match dir.as_str() {
            "" => name.to_string(),
            dir => format!("{dir}/{name}"),
        };
        if let Some(json) = read_json(root, &file("package.json")) {
            for list in DEPENDENCIES {
                names.extend(
                    json[list]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(name, _)| name.clone()),
                );
            }
        }
        if let Some(lock) = read_json(root, &file("package-lock.json")) {
            let packages = lock["packages"].as_object().into_iter().flatten();
            for (_, package) in packages {
                names.extend(
                    package["bin"]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(bin, _)| bin.clone()),
                );
            }
        }
    }
    names
}

/// The JSON in the project file `path`, when it's there and parses.
fn read_json(root: &Path, path: &str) -> Option<Value> {
    let text = crate::tree::read_to_string(root, Path::new(path)).ok()??;
    serde_json::from_str(&text).ok()
}
