//! Toolchain families: which of the lockfiles and toolchain pins every job hashes
//! ([`super::LOCKFILES`], [`super::TOOLCHAIN_PINS`]) belong to one toolchain, and the commands
//! and actions that use it. A job that narrows its inputs (`super::narrow`) hashes only its
//! families' files.

/// One toolchain's files, commands and setup actions.
pub struct Family {
    /// The name a module's `family` and a job's `toolchains` use.
    pub name: &'static str,
    /// Its pins and lockfiles, in the project root.
    pub files: &'static [&'static str],
    /// Commands that use it.
    pub commands: &'static [&'static str],
    /// Its commands that run a task the project defines, which may start anything: the family
    /// is theirs, but a job that runs one isn't narrowed by the top-level default.
    pub tasks: &'static [&'static str],
}

/// Files that can pin any tool, in every job whatever it narrows to.
pub const SHARED_PINS: &[&str] = &[".mise.toml", ".tool-versions", "mise.toml"];

pub const FAMILIES: &[Family] = &[
    Family {
        name: "go",
        files: &[".go-version", "go.sum"],
        commands: &["go", "gofmt"],
        tasks: &[],
    },
    Family {
        name: "java",
        files: &[".java-version"],
        commands: &["java", "javac"],
        tasks: &["gradle", "gradlew", "mvn", "mvnw"],
    },
    Family {
        name: "node",
        files: &[
            ".node-version",
            ".nvmrc",
            "bun.lock",
            "bun.lockb",
            "package-lock.json",
            "pnpm-lock.yaml",
            "yarn.lock",
        ],
        commands: &[
            "bun", "bunx", "corepack", "node", "npm", "npx", "pnpm", "pnpx", "yarn",
        ],
        tasks: &[],
    },
    Family {
        name: "php",
        files: &["composer.lock"],
        commands: &["composer", "php"],
        tasks: &[],
    },
    Family {
        name: "python",
        files: &[".python-version", "Pipfile.lock", "poetry.lock", "uv.lock"],
        commands: &[
            "pip", "pip3", "pipenv", "poetry", "pytest", "python", "python2", "python3", "uv",
            "uvx",
        ],
        tasks: &["tox", "nox"],
    },
    Family {
        name: "ruby",
        files: &[".ruby-version", "Gemfile.lock"],
        commands: &["bundle", "bundler", "gem", "rspec", "rubocop", "ruby"],
        tasks: &["rails", "rake"],
    },
    Family {
        name: "rust",
        files: &["Cargo.lock", "rust-toolchain", "rust-toolchain.toml"],
        commands: &["cargo", "rustc", "rustfmt", "rustup"],
        tasks: &[],
    },
    Family {
        name: "terraform",
        files: &[".terraform-version"],
        commands: &["terraform", "tofu"],
        tasks: &[],
    },
];

/// The family named `name`.
pub fn family(name: &str) -> Option<&'static Family> {
    FAMILIES.iter().find(|family| family.name == name)
}

/// The family whose command or task `program` is.
pub fn of_command(program: &str) -> Option<&'static Family> {
    FAMILIES.iter().find(|family| {
        family.commands.contains(&program)
            || family.tasks.contains(&program)
            || (family.name == "rust" && program.starts_with("cargo-"))
    })
}

/// The family `path` (a pin or lockfile in the project root) belongs to; None for one of
/// [`SHARED_PINS`] and for any other file.
pub fn of_file(path: &str) -> Option<&'static Family> {
    FAMILIES.iter().find(|family| family.files.contains(&path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inputs::{LOCKFILES, TOOLCHAIN_PINS};
    use std::collections::BTreeSet;

    /// The families divide up exactly the files every job hashes: a new lockfile or pin must
    /// be given a family (or be shared) before a narrowed job could drop it by accident.
    #[test]
    fn the_families_divide_the_default_files() {
        let defaults: BTreeSet<&str> = TOOLCHAIN_PINS.iter().chain(LOCKFILES).copied().collect();
        let mut seen = BTreeSet::new();
        for file in FAMILIES
            .iter()
            .flat_map(|family| family.files)
            .chain(SHARED_PINS)
        {
            assert!(seen.insert(*file), "{file} is in two families");
        }
        assert_eq!(seen, defaults);
    }

    /// A module's family is one of these.
    #[test]
    fn every_modules_family_exists() {
        for spec in crate::modules::REGISTRY {
            assert!(
                spec.family.is_empty() || family(spec.family).is_some(),
                "module `{}` names the family `{}`",
                spec.name,
                spec.family
            );
        }
    }
}
