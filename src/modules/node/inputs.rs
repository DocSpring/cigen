//! The files a Node job's install depends on. npm, pnpm and Yarn walk up from the package for
//! their config and workspace files, so the module hashes them in `path` and in every folder
//! above it, up to the project root.
use crate::modules::{in_path, paths};

/// Files in `path` and each folder above it.
const CONFIG_FILES: &[&str] = &[
    "package.json",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "pnpm-workspace.yaml",
    "yarn.lock",
    ".npmrc",
    ".yarnrc",
    ".yarnrc.yml",
    // pnpm checksums its pnpmfile into the lockfile.
    ".pnpmfile.cjs",
    ".pnpmfile.mjs",
    ".yarn/cache/**",
    ".yarn/patches/**",
    ".yarn/plugins/**",
    ".yarn/releases/**",
    "patches/**",
    ".nvmrc",
    ".node-version",
];

/// Files anywhere under `path`.
const NESTED_FILES: &[&str] = &[
    "**/package.json",
    "**/.npmrc",
    "**/.yarnrc",
    "**/.yarnrc.yml",
    "**/patches/**",
];

/// The patterns for `path`: its config files and every `package.json` under it, the same
/// config files in each folder above it, and `extra` (files at paths the config names).
pub fn patterns(path: &str, extra: &[String]) -> Vec<String> {
    // A step can run the package manager inside a nested package, which reads its own config.
    let mut patterns: Vec<String> = NESTED_FILES
        .iter()
        .map(|file| in_path(path, file))
        .collect();
    patterns.extend(paths::in_dirs_up(path, CONFIG_FILES));
    patterns.extend(extra.iter().cloned());
    patterns.sort();
    patterns.dedup();
    patterns
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_files_are_anchored_above_a_nested_path() {
        let patterns = patterns("apps/web", &[]);
        for expected in [
            "apps/web/**/package.json",
            "apps/web/**/.npmrc",
            "apps/web/**/.yarnrc.yml",
            "apps/web/**/patches/**",
            "apps/web/.npmrc",
            "apps/.npmrc",
            "/.npmrc",
            "/package.json",
            ".yarn/plugins/**",
            "apps/.yarn/releases/**",
        ] {
            assert!(
                patterns.contains(&expected.to_string()),
                "{expected}: {patterns:?}"
            );
        }
    }

    #[test]
    fn at_the_root_nested_config_is_an_input() {
        let patterns = patterns(".", &[]);
        for expected in [
            "**/.npmrc",
            "**/.yarnrc",
            "**/.yarnrc.yml",
            "**/patches/**",
            "/.npmrc",
        ] {
            assert!(
                patterns.contains(&expected.to_string()),
                "{expected}: {patterns:?}"
            );
        }
    }
}
