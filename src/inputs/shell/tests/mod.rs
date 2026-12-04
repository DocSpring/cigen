use super::*;
use std::fs;

pub(super) fn read(text: &str, files: &[(&str, &str)]) -> Vec<Seen> {
    read_in(text, files, None)
}

/// Reads `text` as a step run in `step_dir`.
pub(super) fn read_in(text: &str, files: &[(&str, &str)], step_dir: Option<&str>) -> Vec<Seen> {
    let dir = tempfile::tempdir().unwrap();
    for (path, contents) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    let mut reader = Reader::new(dir.path());
    reader.step(
        text,
        "a step",
        step_dir.map_or(StepDir::Root, StepDir::Named),
    );
    reader.seen
}

pub(super) fn families(seen: &[Seen]) -> Vec<&'static str> {
    let mut names: Vec<&str> = seen
        .iter()
        .filter_map(|seen| match seen {
            Seen::Family(name, _) => Some(*name),
            Seen::Opaque(_) => None,
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

pub(super) fn opaque(seen: &[Seen]) -> bool {
    seen.iter().any(|seen| matches!(seen, Seen::Opaque(_)))
}

#[test]
fn family_commands_are_found_in_any_position() {
    for text in [
        "cargo test --workspace",
        "set -e\ncd crates && cargo build",
        "if [ -f Cargo.toml ]; then cargo fmt --check; fi",
        "FOO=1 RUST_LOG=debug cargo nextest run",
        "echo \"$(cargo --version)\"",
        "cargo-nextest run",
        "timeout 10m cargo test",
    ] {
        let seen = read(text, &[("crates/.keep", "")]);
        assert_eq!(families(&seen), ["rust"], "{text}: {seen:?}");
        assert!(!opaque(&seen), "{text}: {seen:?}");
    }
}

#[test]
fn neutral_commands_add_nothing() {
    let text = "set -euo pipefail\nmkdir -p out\necho \"done (ok); really\" > out/log 2>&1\n\
                git diff --exit-code || exit 1\nfor f in a b; do echo $f; done\nprintf '%s' ${HOME}";
    let seen = read(text, &[]);
    assert!(seen.is_empty(), "{seen:?}");
}

#[test]
fn unknown_commands_are_opaque() {
    for text in [
        "make test",
        "vitest run",
        "bash -c 'cargo test'",
        "eval \"$CMD\"",
        "$RUNNER test",
        "sudo -u builder make",
        "find . -name '*.rs' -exec rustfmt-wrapper {} +",
        "x=$(build-tool)",
        "cat <<EOF\n$(make)\nEOF",
        "./scripts/missing.sh",
    ] {
        assert!(opaque(&read(text, &[])), "{text}");
    }
}

#[test]
fn shell_scripts_are_read_and_other_scripts_are_opaque() {
    let files = [
        (
            "scripts/check.sh",
            "#!/usr/bin/env bash\nnode report.js\n. scripts/more.sh\n",
        ),
        ("scripts/more.sh", "bundle exec rake\n"),
        ("bin/rails", "#!/usr/bin/env ruby\nexec 'rails'\n"),
    ];
    let seen = read("sh scripts/check.sh", &files);
    assert_eq!(families(&seen), ["node", "ruby"], "{seen:?}");
    assert!(!opaque(&seen), "{seen:?}");
    assert!(opaque(&read("./bin/rails test", &files)));
}

#[test]
fn heredoc_bodies_are_not_commands() {
    let seen = read(
        "cat > config.toml <<'EOF'\n[section]\nkey = 1\nEOF\necho ok",
        &[],
    );
    assert!(seen.is_empty(), "{seen:?}");
}

#[test]
fn comments_are_ignored() {
    let seen = read("echo hi # then run make\n# make", &[]);
    assert!(seen.is_empty(), "{seen:?}");
}

/// The same script name in two directories: the root's runs nothing, `web`'s runs Bundler.
pub(super) const TWO_CHECKS: &[(&str, &str)] = &[
    ("check.sh", "echo fine\n"),
    ("web/check.sh", "bundle exec rake\n"),
    ("web/sub/.keep", ""),
];

#[test]
fn scripts_resolve_in_the_directory_the_commands_run_in() {
    for (text, dir) in [
        ("cd web && sh check.sh", None),
        ("cd web\n./check.sh", None),
        ("cd web/sub; cd ..; . ./check.sh", None),
        ("sh check.sh", Some("web")),
        ("./check.sh", Some("./web")),
        ("cd sub && sh ../check.sh", Some("web")),
    ] {
        let seen = read_in(text, TWO_CHECKS, dir);
        assert_eq!(families(&seen), ["ruby"], "{text} in {dir:?}: {seen:?}");
        assert!(!opaque(&seen), "{text} in {dir:?}: {seen:?}");
    }
    assert!(read_in("cd web && cd .. && sh check.sh", TWO_CHECKS, None).is_empty());
}

#[test]
fn a_directory_cigen_cannot_follow_makes_scripts_opaque() {
    for (text, dir) in [
        ("cd \"$APP_DIR\" && sh check.sh", None),
        ("cd - && sh check.sh", None),
        ("cd && sh check.sh", None),
        ("pushd web && sh check.sh", None),
        ("cd missing && sh check.sh", None),
        ("cd .. && sh check.sh", None),
        ("sh check.sh", Some("${{ inputs.dir }}")),
        ("sh check.sh", Some("not-yet-made")),
    ] {
        assert!(opaque(&read_in(text, TWO_CHECKS, dir)), "{text} in {dir:?}");
    }
}

#[test]
fn a_script_run_in_a_subshell_keeps_its_cd_to_itself() {
    let files = [
        ("enter.sh", "cd web\n"),
        ("check.sh", "echo fine\n"),
        ("web/check.sh", "bundle exec rake\n"),
    ];
    let seen = read("sh enter.sh && sh check.sh", &files);
    assert!(seen.is_empty(), "{seen:?}");
    let seen = read(". ./enter.sh && sh check.sh", &files);
    assert_eq!(families(&seen), ["ruby"], "{seen:?}");
}

#[test]
fn a_bare_command_runs_from_path_not_the_directory() {
    let files = [("check", "#!/bin/sh\necho fine\n")];
    assert!(opaque(&read("check", &files)));
}

mod hidden;
mod second_review;
