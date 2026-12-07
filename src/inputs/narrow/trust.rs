//! Each toolchain's own commands, for `super::commands::judge`: those that start no project
//! code, and those that do (a build, a test run) and are trusted to stay in the toolchain.

/// Each family's commands that start no project code, and those trusted to stay in the family
/// (see [`Verdict::Trusted`]), as a program and its subcommand (`""` for any or none).
pub(super) const FAMILY: &[(&str, &str, &[&str], &[&str])] = &[
    (
        "go",
        "go",
        &["env", "fmt", "mod", "version"],
        &["build", "install", "test", "vet"],
    ),
    ("go", "gofmt", &[""], &[]),
    ("go", "golangci-lint", &[], &[""]),
    ("java", "javac", &[], &[""]),
    (
        "python",
        "pip",
        &["download", "freeze", "install", "list", "--version"],
        &["install"],
    ),
    (
        "python",
        "pip3",
        &["download", "freeze", "install", "list", "--version"],
        &["install"],
    ),
    ("python", "pipenv", &["--version"], &["install", "sync"]),
    (
        "python",
        "poetry",
        &["config", "lock", "--version"],
        &["install"],
    ),
    (
        "python",
        "uv",
        &["lock", "python", "venv", "--version"],
        &["pip", "sync"],
    ),
    ("python", "pytest", &[], &[""]),
    ("python", "ruff", &[], &[""]),
    ("python", "black", &[], &[""]),
    ("python", "mypy", &[], &[""]),
    ("python", "flake8", &[], &[""]),
    (
        "ruby",
        "bundle",
        &["check", "config", "install", "lock", "--version"],
        &[],
    ),
    (
        "ruby",
        "bundler",
        &["check", "config", "install", "lock", "--version"],
        &[],
    ),
    ("ruby", "gem", &["install", "update", "--version"], &[]),
    ("ruby", "rspec", &[], &[""]),
    ("ruby", "rubocop", &[], &[""]),
    (
        "rust",
        "cargo",
        &[
            "fetch",
            "fmt",
            "generate-lockfile",
            "metadata",
            "tree",
            "update",
            "--version",
        ],
        &[
            "bench", "build", "check", "clippy", "doc", "install", "nextest", "test",
        ],
    ),
    ("rust", "rustc", &["--version"], &[""]),
    ("rust", "rustfmt", &[""], &[]),
    ("rust", "rustup", &[""], &[]),
    ("node", "corepack", &["enable", "install", "prepare"], &[]),
    ("node", "eslint", &[], &[""]),
    ("node", "prettier", &[], &[""]),
    ("node", "stylelint", &[], &[""]),
    ("node", "tsc", &[], &[""]),
    ("node", "jest", &[], &[""]),
    ("node", "vitest", &[], &[""]),
    (
        "terraform",
        "terraform",
        &["fmt", "init", "validate", "version"],
        &[],
    ),
    (
        "terraform",
        "tofu",
        &["fmt", "init", "validate", "version"],
        &[],
    ),
];
