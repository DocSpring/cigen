//! Findings of the second review of PR #26: each one hid a toolchain from a narrowed job.

use super::*;

/// `ci.sh` runs go, `make` is a harmless script in the project, and `web/` has its own.
const FILES: &[(&str, &str)] = &[
    ("ci.sh", "#!/bin/sh\ngo test ./...\n"),
    ("web/ci.sh", "#!/bin/sh\ngo test ./...\n"),
    ("infra/.keep", ""),
    ("sub/Cargo.toml", "[package]\n"),
];

#[test]
fn toolchain_commands_that_run_commands_are_read() {
    for text in [
        "rustup run stable make test",
        "rustup toolchain run stable make",
        "gem exec make",
        "cargo-make make ci",
        "pnpm make",
        "yarn make",
        "yarn workspace web make",
        "bun make",
    ] {
        assert!(opaque(&read(text, FILES)), "{text}");
    }
    let seen = read("rustup run stable ./ci.sh", FILES);
    assert!(families(&seen).contains(&"go"), "{seen:?}");
    // Their own subcommands and the package's scripts are what they look like.
    let files = [("package.json", "{\"scripts\": {\"lint\": \"echo lint\"}}")];
    for text in [
        "pnpm install",
        "pnpm lint",
        "yarn lint",
        "bun install",
        "cargo-nextest run",
    ] {
        let seen = read(text, &files);
        assert!(!opaque(&seen), "{text}: {seen:?}");
    }
}

#[test]
fn an_escaped_or_quoted_toolchain_command_counts() {
    for text in ["\\cargo test", "ca''rgo test", "\"cargo\" test"] {
        let seen = read(text, &[]);
        assert!(families(&seen).contains(&"rust"), "{text}: {seen:?}");
    }
}

#[test]
fn a_conditional_cd_leaves_the_directory_unknown() {
    for text in [
        "if [ -n \"$WEB\" ]; then cd web; fi\n./ci.sh",
        "if [ -n \"$WEB\" ]; then\n  cd web\nfi\n./ci.sh",
        "test -n \"$WEB\" && cd web\n./ci.sh",
        "[ -d web ] || cd web\n./ci.sh",
        "for d in web; do cd $d; done\n./ci.sh",
        "while false; do\n  cd web\ndone\n./ci.sh",
        "case $X in a) cd web;; esac\n./ci.sh",
    ] {
        let seen = read(text, FILES);
        assert!(opaque(&seen), "{text}: {seen:?}");
    }
    // An unconditional cd is still followed.
    let seen = read("set -e\ncd web && cd .. && ./ci.sh || exit 1", FILES);
    assert!(!opaque(&seen), "{seen:?}");
}

#[test]
fn options_that_change_a_tools_directory_are_followed_or_opaque() {
    for text in [
        "pnpm --filter web exec ./ci.sh",
        "pnpm -r exec ./ci.sh",
        "npm exec --workspace web -- ./ci.sh",
        "find . -execdir ./ci.sh {} +",
        "cargo test --manifest-path \"$DIR/Cargo.toml\"",
        "terraform -chdir=missing plan",
    ] {
        assert!(opaque(&read(text, FILES)), "{text}");
    }
    let dirs = |text: &str| {
        let dir = tempfile::tempdir().unwrap();
        for (path, contents) in FILES {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        }
        let mut reader = Reader::new(dir.path());
        reader.step(text, "a step", StepDir::Root);
        assert!(!opaque(&reader.seen), "{text}: {:?}", reader.seen);
        reader.dirs
    };
    let has = |text: &str, family: &'static str, dir: &str| {
        let found = dirs(text);
        assert!(
            found.contains(&(family, dir.to_string())),
            "{text}: {found:?}"
        );
    };
    has("yarn --cwd web install", "node", "web");
    has("pnpm -C web install", "node", "web");
    has("pnpm --dir=web install", "node", "web");
    has("terraform -chdir=infra plan", "terraform", "infra");
    has("cargo test --manifest-path sub/Cargo.toml", "rust", "sub");
    has("go -C infra test ./...", "go", "infra");
    // A runner in another directory runs its command there.
    let seen = read("yarn --cwd web exec ./ci.sh", FILES);
    assert!(
        families(&seen).contains(&"go") && !opaque(&seen),
        "{seen:?}"
    );
}

#[test]
fn a_quoted_circleci_parameter_as_the_command_is_opaque() {
    for text in [
        "\"<< parameters.cmd >>\"",
        "'<< parameters.cmd >>' --verbose",
    ] {
        assert!(opaque(&read(text, &[])), "{text}");
    }
}

#[test]
fn settings_that_name_commands_are_opaque() {
    for text in [
        "alias cargo=make",
        "sort --compress-program=make f",
        "GIT_EXTERNAL_DIFF=make git diff",
        "export GIT_SSH_COMMAND=make",
        "git config core.hooksPath hooks",
        "git config --global alias.ci '!make'",
    ] {
        assert!(opaque(&read(text, &[])), "{text}");
    }
    let seen = read(
        "git config --global user.name bot && git config --global --add safe.directory \"$PWD\" && \
         git config --get remote.origin.url && sort -u f",
        &[],
    );
    assert!(seen.is_empty(), "{seen:?}");
}
