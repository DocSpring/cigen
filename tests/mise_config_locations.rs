//! #569: mise reads config from more places than `mise.toml`: `.miserc.toml`, each
//! `MISE_ENV`'s config, `.config/`, `mise/`, `.mise/` and `conf.d/`, and a monorepo task's
//! directory (`mise //server:install`). Editing any of them moves the job's hash.

mod support;

use support::working_directory::{job_hash, step};

fn config(command: &str, extra: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n{extra}        \
         inputs: ['src/**']\n        steps:\n{}",
        step(command)
    )
}

/// The hash of a job that runs `command`, with `files` beside it and `edited` holding `text`.
fn hash(command: &str, extra: &str, files: &[(&str, &str)], edited: &str, text: &str) -> String {
    let config = config(command, extra);
    let mut all: Vec<(&str, &str)> = vec![
        (".cigen/config.yml", config.as_str()),
        ("src/lib.rs", "pub fn one() {}\n"),
    ];
    all.extend(files.iter().filter(|(path, _)| *path != edited).copied());
    all.push((edited, text));
    job_hash(&all)
}

fn editing_moves_the_hash(command: &str, extra: &str, files: &[(&str, &str)], edited: &str) {
    let one = hash(command, extra, files, edited, "one = 1\n");
    assert_eq!(
        one,
        hash(command, extra, files, edited, "one = 1\n"),
        "{command} {edited}: stable"
    );
    assert_ne!(
        one,
        hash(command, extra, files, edited, "two = 2\n"),
        "{command} {extra}{edited}: editing it must move the hash"
    );
}

#[test]
fn every_config_mise_reads_at_the_root_is_an_input() {
    let files = [("mise.toml", "[tools]\nrust = '1.80'\n")];
    for extra in ["", "        toolchains: [rust]\n"] {
        for edited in [
            ".miserc.toml",
            "mise.ci.toml",
            ".mise.ci.local.toml",
            ".config/mise.toml",
            ".config/mise/config.toml",
            ".config/mise/config.ci.toml",
            ".config/mise/conf.d/tools.toml",
            "mise/config.toml",
            ".mise/config.toml",
            ".mise/conf.d/extra.toml",
        ] {
            editing_moves_the_hash("cargo test", extra, &files, edited);
        }
    }
}

/// A config's `[env]` targets count wherever the config is.
#[test]
fn an_env_file_a_ci_config_loads_is_an_input() {
    let files = [
        ("mise.ci.toml", "[env]\n_.file = '.env.ci'\n"),
        (".env.ci", "A=1\n"),
    ];
    editing_moves_the_hash("cargo test", "", &files, ".env.ci");
}

/// A step that runs in `web` reads `web`'s configs, and its config directories.
#[test]
fn configs_in_a_steps_directory_are_inputs() {
    let files: [(&str, &str); 0] = [];
    for edited in [
        "web/.config/mise.toml",
        "web/mise.ci.toml",
        "web/.mise/conf.d/a.toml",
    ] {
        editing_moves_the_hash("cd web && npm test", "", &files, edited);
    }
}

/// `mise //server:install` reads `server`'s configs without running there (Immich's CI).
#[test]
fn a_monorepo_task_directory_is_an_input() {
    let files = [("mise.toml", "[monorepo]\nconfig_roots = ['server']\n")];
    for command in [
        "mise //server:install",
        "mise run //server:install",
        "mise run //server/:install",
    ] {
        for edited in [
            "server/mise.toml",
            "server/.mise.toml",
            "server/.config/mise.toml",
            "server/.tool-versions",
        ] {
            editing_moves_the_hash(command, "", &files, edited);
        }
    }
    // `//...` reaches every directory.
    editing_moves_the_hash("mise run //...:test", "", &files, "apps/web/mise.toml");
}

/// A job that names no monorepo task doesn't hash another directory's configs.
#[test]
fn a_config_in_another_directory_isnt_an_input() {
    let files: [(&str, &str); 0] = [];
    let one = hash("cargo test", "", &files, "server/mise.toml", "one = 1\n");
    assert_eq!(
        one,
        hash("cargo test", "", &files, "server/mise.toml", "two = 2\n")
    );
}

/// `mise -C dir` and `--cd dir` read `dir`'s configs and pins, as `//dir:task` does (#934).
#[test]
fn mise_sent_to_a_directory_reads_its_configs() {
    let files: [(&str, &str); 0] = [];
    for command in [
        "mise -C server install",
        "mise -C ./server/ run test",
        "mise -Cserver install",
    ] {
        for edited in [
            "server/mise.toml",
            "server/.config/mise.toml",
            "server/.tool-versions",
        ] {
            editing_moves_the_hash(command, "", &files, edited);
        }
    }
    // `--cd` holds the word `cd`, which the strict grammar reads as a move it can't follow: the
    // job runs every time, whatever changes.
    for command in ["mise --cd server run test", "mise --cd=./server install"] {
        let one = hash(command, "", &files, "server/mise.toml", "one = 1\n");
        assert_ne!(
            one,
            hash(command, "", &files, "server/mise.toml", "one = 1\n"),
            "{command}"
        );
    }
}

/// A directory cigen can't place may be any: the job always runs.
#[test]
fn mise_sent_where_cigen_cant_place_reads_every_config() {
    let files = [("apps/web/mise.toml", "one = 1\n")];
    for command in [
        "mise -C ../elsewhere install",
        "mise -C ~/app install",
        "mise -C /opt/app install",
    ] {
        editing_moves_the_hash(command, "", &files, "apps/web/mise.toml");
    }
}

/// The variables that send mise to another config (#934): a literal path in the project is
/// hashed, from the job's `env:` or the step's text.
#[test]
fn a_config_a_mise_setting_names_is_an_input() {
    let files = [("mise.toml", "[tools]\nrust = '1.80'\n")];
    for (extra, command, edited) in [
        (
            "        env:\n          MISE_CONFIG_FILE: ci/mise.toml\n",
            "cargo test",
            "ci/mise.toml",
        ),
        (
            "        env:\n          MISE_CONFIG_DIR: ci/mise\n",
            "cargo test",
            "ci/mise/tools.toml",
        ),
        (
            "        env:\n          MISE_OVERRIDE_CONFIG_FILENAMES: mise.toml:ci-tools.toml\n",
            "cargo test",
            "ci-tools.toml",
        ),
        (
            "        env:\n          MISE_DEFAULT_CONFIG_FILENAME: tools.toml\n",
            "cd web && cargo test",
            "web/tools.toml",
        ),
        (
            "        env:\n          MISE_OVERRIDE_TOOL_VERSIONS_FILENAMES: .versions\n",
            "cargo test",
            ".versions",
        ),
        (
            "",
            "export MISE_CONFIG_FILE=ci/mise.toml && cargo test",
            "ci/mise.toml",
        ),
        (
            "",
            "MISE_CONFIG_FILE='ci/mise.toml' mise install",
            "ci/mise.toml",
        ),
    ] {
        editing_moves_the_hash(command, extra, &files, edited);
    }
}

/// A setting cigen can't place sends mise anywhere: the job always runs.
#[test]
fn a_mise_setting_cigen_cant_place_makes_the_hash_used_once() {
    let files: [(&str, &str); 0] = [];
    for (extra, command) in [
        (
            "        env:\n          MISE_CONFIG_FILE: /etc/mise.toml\n",
            "cargo test",
        ),
        (
            "        env:\n          MISE_CONFIG_DIR: ~/.config/ci\n",
            "cargo test",
        ),
        (
            "        env:\n          MISE_OVERRIDE_CONFIG_FILENAMES: ../x.toml\n",
            "cargo test",
        ),
        ("", "export MISE_CONFIG_FILE=\"$CI_CONFIG\" && cargo test"),
        ("", "read MISE_CONFIG_FILE < x && cargo test"),
    ] {
        let one = hash(command, extra, &files, "src/other.rs", "x\n");
        assert_ne!(
            one,
            hash(command, extra, &files, "src/other.rs", "x\n"),
            "{extra}{command}"
        );
    }
}
