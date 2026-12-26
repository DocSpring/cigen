//! #569: mise reads more than `mise.toml`: `mise.lock`, `mise.local.toml`, and the files its
//! `[env]` directives load (`_.file`, `_.source`, `_.path`). Editing any of them moves the
//! job's hash, in a job that narrows its toolchains too.

mod support;

use support::working_directory::{job_hash, step};

fn config(extra: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n{extra}        \
         inputs: ['src/**']\n        steps:\n{}",
        step("cargo test")
    )
}

const MISE: &str = "[tools]\nrust = '1.80'\n\n[env]\n_.file = ['.env', '{{config_root}}/ci/vars.json']\n\
                    _.source = './scripts/env.sh'\n_.path = ['./bin']\n";

/// Asserts that editing `edited` moves the hash of the job, written with `extra` job keys.
fn editing_moves_the_hash(extra: &str, edited: &str) {
    let config = config(extra);
    let hash = |text: &str| {
        let mut files = vec![
            (".cigen/config.yml", config.as_str()),
            ("src/lib.rs", "pub fn one() {}\n"),
            ("mise.toml", MISE),
            ("mise.lock", "[tools.rust]\nversion = \"1.80.1\"\n"),
            ("mise.local.toml", "[tools]\nrust = '1.80'\n"),
            (".env", "A=1\n"),
            ("ci/vars.json", "{}\n"),
            ("scripts/env.sh", "export B=1\n"),
            ("bin/tool", "#!/bin/sh\n"),
        ];
        files.retain(|(path, _)| *path != edited);
        files.push((edited, text));
        job_hash(&files)
    };
    let one = hash("one\n");
    assert_eq!(
        one,
        hash("one\n"),
        "{extra}{edited}: the hash must be stable"
    );
    assert_ne!(
        one,
        hash("two\n"),
        "{extra}{edited}: editing it must move the hash"
    );
}

#[test]
fn what_mise_reads_is_an_input() {
    for extra in ["", "        toolchains: [rust]\n"] {
        for edited in [
            "mise.lock",
            "mise.local.toml",
            ".env",
            "ci/vars.json",
            "scripts/env.sh",
            "bin/tool",
        ] {
            editing_moves_the_hash(extra, edited);
        }
    }
}

/// A file mise loads from a place cigen can't see makes the job run every time.
#[test]
fn an_env_file_cigen_cant_place_makes_the_hash_used_once() {
    let config = config("");
    let hash = || {
        job_hash(&[
            (".cigen/config.yml", config.as_str()),
            ("src/lib.rs", "pub fn one() {}\n"),
            ("mise.toml", "[env]\n_.file = '{{env.HOME}}/.env'\n"),
        ])
    };
    assert_ne!(hash(), hash());
}

/// A `_.path` directory outside the project is the machine's, like the image's tools: it
/// leaves the hash stable, where a `_.file` there makes it a value used once.
#[test]
fn a_path_outside_the_project_is_the_machines() {
    let config = config("");
    let hash = |mise: &str| {
        job_hash(&[
            (".cigen/config.yml", config.as_str()),
            ("src/lib.rs", "pub fn one() {}\n"),
            ("mise.toml", mise),
        ])
    };
    for outside in [
        "[env]\n_.path = ['{{env.HOME}}/.cargo/bin', '/opt/x/bin', '~/bin']\n",
        "[env]\n_.path = '../elsewhere/bin'\n",
    ] {
        assert_eq!(hash(outside), hash(outside), "{outside}");
    }
    for outside in [
        "[env]\n_.file = '/opt/x/.env'\n",
        "[env]\n_.source = '~/env.sh'\n",
    ] {
        assert_ne!(hash(outside), hash(outside), "{outside}");
    }
}

/// `{{ config_root }}` with spaces, and the config's own directory, are inside the project
/// (#932 review): a script there is an input.
#[test]
fn a_path_in_the_configs_own_directory_is_an_input() {
    let config = config("");
    let hash = |mise: &str, script: &str| {
        job_hash(&[
            (".cigen/config.yml", config.as_str()),
            ("src/lib.rs", "pub fn one() {}\n"),
            ("mise.toml", mise),
            ("bin/tool", script),
            (".env", script),
        ])
    };
    for mise in [
        "[env]\n_.path = '{{ config_root }}/bin'\n",
        "[env]\n_.file = '{{ config_root }}/.env'\n",
        "[env]\n_.path = '.'\n",
        "[env]\n_.path = './'\n",
        "[env]\n_.path = '{{config_root}}'\n",
    ] {
        let one = hash(mise, "one\n");
        assert_eq!(one, hash(mise, "one\n"), "{mise}");
        assert_ne!(one, hash(mise, "two\n"), "{mise}");
    }
}
