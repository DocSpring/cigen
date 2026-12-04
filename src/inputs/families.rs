//! Toolchain families: the pins and lockfiles of one toolchain, and the commands that read
//! them. Every job gets every family's files unless it sets `narrow_inputs`; a narrowed job
//! gets only the families it uses (`super::narrow`).

/// One toolchain's files and commands.
pub struct Family {
    pub name: &'static str,
    /// Pins and lockfiles, relative to the project root (or a module's `path`).
    pub files: &'static [&'static str],
    /// Commands that use the toolchain.
    pub commands: &'static [&'static str],
    /// Command prefixes that use it, such as `cargo-` for `cargo-nextest`.
    pub prefixes: &'static [&'static str],
}

/// Files that can pin any tool (and put shims in front of every command): in every job.
pub const SHARED_PINS: &[&str] = &[
    ".config/mise.toml",
    ".config/mise/config.toml",
    ".mise.local.toml",
    ".mise.toml",
    ".mise/config.toml",
    ".tool-versions",
    "mise.local.toml",
    "mise.toml",
    "mise/config.toml",
];

pub const FAMILIES: &[Family] = &[
    Family {
        name: "go",
        files: &[".go-version", "go.mod", "go.sum", "go.work", "go.work.sum"],
        commands: &["go", "gofmt"],
        prefixes: &[],
    },
    Family {
        name: "java",
        files: &[
            ".java-version",
            ".mvn/wrapper/maven-wrapper.properties",
            "gradle/wrapper/gradle-wrapper.properties",
        ],
        commands: &["gradle", "java", "javac", "mvn"],
        prefixes: &[],
    },
    Family {
        name: "node",
        files: &[
            ".node-version",
            ".npmrc",
            ".nvmrc",
            ".yarnrc.yml",
            "bun.lock",
            "bun.lockb",
            "package-lock.json",
            "pnpm-lock.yaml",
            "yarn.lock",
        ],
        commands: &[
            "bun", "bunx", "corepack", "node", "npm", "npx", "pnpm", "pnpx", "yarn",
        ],
        prefixes: &[],
    },
    Family {
        name: "php",
        files: &["composer.lock"],
        commands: &["composer", "php"],
        prefixes: &[],
    },
    Family {
        name: "python",
        files: &[".python-version", "Pipfile.lock", "poetry.lock", "uv.lock"],
        commands: &[
            "pip", "pip3", "pipenv", "poetry", "pytest", "python", "python3", "uv", "uvx",
        ],
        prefixes: &[],
    },
    Family {
        name: "ruby",
        files: &[".ruby-version", "Gemfile.lock"],
        commands: &[
            "bundle", "bundler", "gem", "irb", "rails", "rake", "rspec", "rubocop", "ruby",
        ],
        prefixes: &[],
    },
    Family {
        name: "rust",
        files: &["Cargo.lock", "rust-toolchain", "rust-toolchain.toml"],
        commands: &["cargo", "cross", "rustc", "rustup", "rustfmt"],
        prefixes: &["cargo-"],
    },
    Family {
        name: "terraform",
        files: &[".terraform-version", ".terraform.lock.hcl"],
        commands: &["terraform"],
        prefixes: &[],
    },
];

/// The family named `name`.
pub fn family(name: &str) -> Option<&'static Family> {
    FAMILIES.iter().find(|family| family.name == name)
}

/// The family whose command `word` is, if any.
pub fn family_of_command(word: &str) -> Option<&'static Family> {
    FAMILIES.iter().find(|family| {
        family.commands.contains(&word)
            || family
                .prefixes
                .iter()
                .any(|prefix| word.starts_with(prefix) && word.len() > prefix.len())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_belong_to_one_family() {
        assert_eq!(family_of_command("pnpm").map(|f| f.name), Some("node"));
        assert_eq!(
            family_of_command("cargo-nextest").map(|f| f.name),
            Some("rust")
        );
        assert_eq!(family_of_command("cargo-").map(|f| f.name), None);
        assert_eq!(family_of_command("make").map(|f| f.name), None);
        let mut seen = std::collections::BTreeSet::new();
        for family in FAMILIES {
            for command in family.commands {
                assert!(seen.insert(*command), "`{command}` is in two families");
            }
        }
    }

    #[test]
    fn every_module_has_a_family() {
        for spec in crate::modules::REGISTRY {
            assert!(family(spec.family).is_some(), "{}", spec.name);
        }
    }
}
