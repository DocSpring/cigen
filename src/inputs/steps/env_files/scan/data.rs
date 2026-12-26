//! Which files the search reads as data and which as programs. A program may run what it names,
//! so the search follows every name in it; a data file (`CHANGES`, a `.patch`, a `.md`) runs
//! nothing itself. A data file a text names only as data (`scan/mentions.rs`: on a line that
//! holds no word that may run it, in a file that runs nothing it reads) is searched for the
//! environment files' names, but what it names isn't followed, and nothing in it that cigen can't
//! follow refuses the job (#780, #793). A data file a text runs (`. ci/env`, `bash tools/setup`,
//! any line of a shell script that isn't a comment) is read as a program.
//!
//! Data is an allowlist: a file is a program unless its name says data and nothing about the file
//! says it may run. A script type cigen doesn't know, or a config file that runs commands, is
//! followed.

use super::Scan;
use std::path::Path;

/// Extensions of files no tool runs: prose, patches, tables, lock files, images and fonts.
const DATA_EXTENSIONS: &[&str] = &[
    "md", "markdown", "rst", "txt", "adoc", "patch", "diff", "csv", "tsv", "lock", "png", "jpg",
    "jpeg", "gif", "webp", "avif", "bmp", "ico", "tif", "tiff", "svg", "woff", "woff2", "ttf",
    "otf", "eot",
];

/// Names of a project's prose files, matched in any case, alone or with a `DATA_EXTENSIONS`
/// extension (`CHANGES`, `License.txt`).
const DATA_NAMES: &[&str] = &[
    "changes",
    "changelog",
    "history",
    "news",
    "license",
    "licence",
    "copying",
    "readme",
    "authors",
    "notice",
    "contributors",
];

/// Where GitHub, GitLab and Gitea read a code owners file, matched in any case. Each tool
/// reads its list of owners; none runs it.
const CODEOWNERS: &[&str] = &["codeowners", ".github/codeowners", "docs/codeowners"];

/// Extensions of structured config files, data unless `RUNS_COMMANDS` names the file.
const CONFIG_EXTENSIONS: &[&str] = &["json", "jsonc", "yaml", "yml", "toml", "ini", "cfg"];

/// Config files known to run commands or scripts they name: task runners, hook managers, package
/// managers and tools whose settings name a program. A tool whose config runs commands is one
/// line here. Matched by file name, in any case; an entry with a `/` by the end of the path.
const RUNS_COMMANDS: &[&str] = &[
    // Package managers and their workspaces (`scripts`, `pnpmfile`, `yarnPath`).
    "package.json",
    "pnpm-workspace.yaml",
    ".yarnrc.yml",
    "composer.json",
    "deno.json",
    "deno.jsonc",
    // Task runners.
    "taskfile.yml",
    "taskfile.yaml",
    "taskfile.dist.yml",
    "taskfile.dist.yaml",
    "project.json",
    "nx.json",
    "turbo.json",
    "mise.toml",
    ".mise.toml",
    "mise.local.toml",
    ".mise.local.toml",
    ".mise/config.toml",
    "mise/config.toml",
    ".config/mise.toml",
    ".config/mise/config.toml",
    ".cargo/config.toml",
    ".cargo/config",
    // Python's project and test tools (poe, hatch and pdm scripts; tox commands).
    "pyproject.toml",
    "tox.ini",
    "setup.cfg",
    // Hook managers.
    ".pre-commit-config.yaml",
    ".pre-commit-config.yml",
    ".pre-commit-hooks.yaml",
    "lefthook.yml",
    "lefthook.yaml",
    ".lefthook.yml",
    ".lefthook.yaml",
    "lefthook-local.yml",
    "lefthook-local.yaml",
    // Test runners whose settings load files (`setupFiles`).
    "jest.config.json",
    // GitHub's local actions, and compose files' commands.
    "action.yml",
    "action.yaml",
    "docker-compose.yml",
    "docker-compose.yaml",
    "compose.yml",
    "compose.yaml",
];

/// Whether `relative`'s name alone says data: a `DATA_EXTENSIONS` extension, a `DATA_NAMES`
/// name, a `CODEOWNERS` file, or a config extension on a file `RUNS_COMMANDS` doesn't name.
fn data_name(relative: &str) -> bool {
    let lower = relative.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, Some(ext)),
        _ => (name, None),
    };
    let data_extension = extension.is_some_and(|ext| DATA_EXTENSIONS.contains(&ext));
    let named = extension.is_none() && DATA_NAMES.contains(&stem);
    if data_extension || named || CODEOWNERS.contains(&lower.as_str()) {
        return true;
    }
    let runs = |entry: &&str| match entry.contains('/') {
        true => lower == *entry || lower.ends_with(&format!("/{entry}")),
        false => name == *entry,
    };
    extension.is_some_and(|ext| CONFIG_EXTENSIONS.contains(&ext)) && !RUNS_COMMANDS.iter().any(runs)
}

impl Scan<'_> {
    /// Whether the project file `relative` is data: its name says so (`data_name`), and it has
    /// no `#!` line and no executable mode in git. A link, a file in a submodule and a file
    /// cigen can't read count as programs.
    pub(super) fn data(&self, relative: &str) -> bool {
        if !data_name(relative) || self.in_submodule(relative) {
            return false;
        }
        let path = Path::new(relative);
        if crate::tree::is_link(self.root, path).unwrap_or(true)
            || crate::tree::is_executable(self.root, path).unwrap_or(true)
        {
            return false;
        }
        crate::tree::read(self.root, path)
            .ok()
            .flatten()
            .is_some_and(|bytes| !bytes.starts_with(b"#!"))
    }
}

#[cfg(test)]
mod tests {
    use super::data_name;

    #[test]
    fn only_listed_names_are_data() {
        for name in [
            "CHANGES",
            "docs/CHANGELOG.md",
            "License.txt",
            "NOTICE",
            "patches/x.patch",
            "notes.txt",
            "a/b.rst",
            "data/rows.csv",
            "img/logo.svg",
            "config/settings.yaml",
            "tsconfig.json",
            "setup.toml",
            "pnpm-lock.yaml",
            "CODEOWNERS",
            ".github/CODEOWNERS",
            "docs/codeowners",
        ] {
            assert!(data_name(name), "{name}");
        }
        for name in [
            "ci/env",
            "tools/run.zsh",
            "run.bat",
            "x.fish",
            "build.gradle",
            "tools/unknown-ext.qq",
            "Makefile",
            "CHANGES.sh",
            "README.py",
            ".pre-commit-config.yaml",
            "lefthook.yml",
            "pyproject.toml",
            "tox.ini",
            "sub/package.json",
            "pnpm-workspace.yaml",
            "mise.toml",
            ".config/mise/config.toml",
            ".cargo/config.toml",
            "action.yml",
            "compose.yaml",
            "Taskfile.yml",
            "tools/CODEOWNERS",
            ".github/CODEOWNERS.sh",
        ] {
            assert!(!data_name(name), "{name}");
        }
    }
}
