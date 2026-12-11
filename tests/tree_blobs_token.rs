//! Fast defaults, PR 2b: the token for a blob fetch. A fake `git` on `PATH` records every call's
//! arguments and environment, fails every fetch (as a private repository without credentials
//! would) and runs the real git for anything else.
//!
//! - The fetch first tries git's own credentials, with no token.
//! - Then, with `CIGEN_CHECKOUT_TOKEN` set and an https:// promisor remote, once more with the
//!   token as a header scoped to that remote's exact URL, in `GIT_CONFIG_VALUE_0` only: never in
//!   any git's arguments, never in another variable, never in `.git/config`.
//! - Redirects are off on every fetch.
//! - A remote that isn't https:// never gets the token.
//!
//! The fake fails a fetch without reading the IDs cigen writes to its stdin, so cigen's write may
//! find the pipe closed: that's a failed fetch like any other, and the count is exact (#598).
#![cfg(unix)]

mod support;

use base64::Engine;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::partial_clone::{PartialClone, git, serve};

const TOKEN: &str = "s3cret-checkout-token";

fn origin() -> FixtureRepo {
    let origin = FixtureRepo::new();
    origin
        .write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "modules:\n  - rust\ninputs: \"src/**\"\nsteps:\n  - run: cargo test\n",
        )
        .write(
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .write("rust-toolchain.toml", "[toolchain]\nchannel = \"1.80.1\"\n")
        .write("src/lib.rs", "pub fn one() -> u8 { 1 }\n");
    origin.commit("initial");
    serve(&origin);
    origin
}

/// A directory holding the fake `git`, which logs to `log` and runs `real` for all but fetch.
fn fake_git(bin: &Path, log: &Path, real: &str) {
    let script = format!(
        "#!/bin/sh\n\
         {{ echo '--- call'; for arg in \"$@\"; do printf 'ARG %s\\n' \"$arg\"; done; \
         env | sed 's/^/ENV /'; }} >> '{log}'\n\
         for arg in \"$@\"; do\n  if [ \"$arg\" = fetch ]; then\n\
         echo 'fatal: Authentication failed' >&2\n    exit 128\n  fi\ndone\n\
         exec '{real}' \"$@\"\n",
        log = log.display(),
    );
    let path = bin.join("git");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Each git call's lines (`ARG …` and `ENV …`), in order.
fn calls(log: &Path) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    text.split("--- call\n")
        .filter(|call| !call.is_empty())
        .map(|call| call.lines().map(str::to_string).collect())
        .collect()
}

fn is_fetch(call: &[String]) -> bool {
    call.iter().any(|line| line == "ARG fetch")
}

/// Hashes the clone with the fake git first on `PATH` and `token` set (or not), twice; returns
/// both hashes and every git call.
fn hash_with_fake_git(clone: &Path, token: Option<&str>) -> (String, String, Vec<Vec<String>>) {
    hash_with_fake_git_env(clone, token, &[])
}

/// [`hash_with_fake_git`], with `extra` set in cigen's environment.
fn hash_with_fake_git_env(
    clone: &Path,
    token: Option<&str>,
    extra: &[(&str, &str)],
) -> (String, String, Vec<Vec<String>>) {
    let bin = tempfile::tempdir().unwrap();
    let log = bin.path().join("git.log");
    let real = String::from_utf8(
        std::process::Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    fake_git(bin.path(), &log, real.trim());
    let path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap()
    );
    let run = || {
        let mut command = support::cigen();
        command
            .current_dir(clone)
            .args(["hash", "--job", "test"])
            .env("PATH", &path)
            .env_remove("CIGEN_CHECKOUT_TOKEN")
            .envs(extra.iter().copied());
        if let Some(token) = token {
            command.env("CIGEN_CHECKOUT_TOKEN", token);
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let (once, again) = (run(), run());
    (once, again, calls(&log))
}

#[test]
fn the_token_goes_only_to_the_https_remote_and_only_in_the_environment() {
    let origin = origin();
    let clone = PartialClone::new(&origin, &["/.cigen/", "/src/"], true);
    let url = "https://Example.invalid/acme/app.git/";
    git(&clone.path(), &["remote", "set-url", "origin", url]);
    let (once, again, calls) = hash_with_fake_git(&clone.path(), Some(TOKEN));
    assert_ne!(
        once, again,
        "a blob nobody could fetch makes the hash a value used once"
    );

    let basic = base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{TOKEN}"));
    let fetches: Vec<&Vec<String>> = calls.iter().filter(|call| is_fetch(call)).collect();
    // Per run: one without the token, then one with it.
    assert_eq!(fetches.len(), 4, "{fetches:#?}");
    for (at, fetch) in fetches.iter().enumerate() {
        assert!(
            fetch.contains(&"ARG http.followRedirects=false".to_string()),
            "{fetch:#?}"
        );
        let count = fetch
            .iter()
            .find(|line| line.starts_with("ENV GIT_CONFIG_COUNT="));
        if at % 2 == 0 {
            assert_eq!(
                count, None,
                "the first try uses git's own credentials: {fetch:#?}"
            );
        } else {
            assert_eq!(count.map(String::as_str), Some("ENV GIT_CONFIG_COUNT=1"));
            assert!(
                fetch.contains(
                    &"ENV GIT_CONFIG_KEY_0=http.https://example.invalid/acme/app.git.extraheader"
                        .to_string()
                ),
                "{fetch:#?}"
            );
            assert!(
                fetch.contains(&format!(
                    "ENV GIT_CONFIG_VALUE_0=AUTHORIZATION: basic {basic}"
                )),
                "{fetch:#?}"
            );
        }
    }
    for call in &calls {
        for line in call {
            assert!(!line.contains(TOKEN), "the raw token reached a git: {line}");
            if line.contains(&basic) {
                assert!(
                    line.starts_with("ENV GIT_CONFIG_VALUE_0="),
                    "the header leaked: {line}"
                );
            }
        }
    }
    let config = std::fs::read_to_string(clone.path().join(".git/config")).unwrap();
    assert!(
        !config.contains(TOKEN) && !config.contains(&basic),
        "{config}"
    );
}

#[test]
fn a_remote_that_isnt_https_never_gets_the_token() {
    let origin = origin();
    let clone = PartialClone::new(&origin, &["/.cigen/", "/src/"], true);
    let (once, again, calls) = hash_with_fake_git(&clone.path(), Some(TOKEN));
    assert_ne!(once, again, "a value used once");
    let fetches: Vec<&Vec<String>> = calls.iter().filter(|call| is_fetch(call)).collect();
    assert_eq!(
        fetches.len(),
        2,
        "one try per run, without the token: {fetches:#?}"
    );
    for call in &calls {
        assert!(
            !call
                .iter()
                .any(|line| line.starts_with("ENV GIT_CONFIG_COUNT=")),
            "{call:#?}"
        );
    }
}

#[test]
fn without_the_variable_one_fetch_tries_and_the_message_names_it() {
    let origin = origin();
    let clone = PartialClone::new(&origin, &["/.cigen/", "/src/"], true);
    git(
        &clone.path(),
        &[
            "remote",
            "set-url",
            "origin",
            "https://example.invalid/acme/app.git",
        ],
    );
    let (once, again, calls) = hash_with_fake_git(&clone.path(), None);
    assert_ne!(once, again, "a value used once");
    assert_eq!(calls.iter().filter(|call| is_fetch(call)).count(), 2);
    let error = cigen::tree::read_to_string(&clone.path(), Path::new("rust-toolchain.toml"));
    // Without the fake git the real fetch fails too (example.invalid doesn't resolve).
    let error = format!("{:#}", error.unwrap_err());
    assert!(error.contains("CIGEN_CHECKOUT_TOKEN"), "{error}");
}

/// Every git cigen runs refuses to fetch lazily, and none sees the token variable.
#[test]
fn no_git_cigen_runs_fetches_lazily_or_sees_the_token() {
    let origin = origin();
    let clone = PartialClone::new(&origin, &["/.cigen/", "/src/"], true);
    let (_, _, calls) = hash_with_fake_git(&clone.path(), Some(TOKEN));
    assert!(!calls.is_empty());
    for call in &calls {
        assert!(
            call.contains(&"ENV GIT_NO_LAZY_FETCH=1".to_string()),
            "{call:#?}"
        );
        assert!(
            !call
                .iter()
                .any(|line| line.starts_with("ENV CIGEN_CHECKOUT_TOKEN=")),
            "{call:#?}"
        );
    }
}

/// A `GIT_CONFIG_COUNT` the environment already has (a CI step's `safe.directory`) is kept: the
/// token's header goes in the next slot.
#[test]
fn the_token_goes_after_config_the_environment_already_has() {
    let origin = origin();
    let clone = PartialClone::new(&origin, &["/.cigen/", "/src/"], true);
    git(
        &clone.path(),
        &[
            "remote",
            "set-url",
            "origin",
            "https://example.invalid/acme/app.git",
        ],
    );
    let extra = [
        ("GIT_CONFIG_COUNT", "1"),
        ("GIT_CONFIG_KEY_0", "safe.directory"),
        ("GIT_CONFIG_VALUE_0", "*"),
    ];
    let (_, _, calls) = hash_with_fake_git_env(&clone.path(), Some(TOKEN), &extra);
    let with_token: Vec<&Vec<String>> = calls
        .iter()
        .filter(|call| {
            is_fetch(call)
                && call
                    .iter()
                    .any(|line| line.starts_with("ENV GIT_CONFIG_KEY_1="))
        })
        .collect();
    assert!(!with_token.is_empty(), "{calls:#?}");
    for fetch in with_token {
        assert!(
            fetch.contains(&"ENV GIT_CONFIG_COUNT=2".to_string()),
            "{fetch:#?}"
        );
        assert!(
            fetch.contains(&"ENV GIT_CONFIG_KEY_0=safe.directory".to_string()),
            "{fetch:#?}"
        );
        assert!(
            fetch.contains(
                &"ENV GIT_CONFIG_KEY_1=http.https://example.invalid/acme/app.git.extraheader"
                    .to_string()
            ),
            "{fetch:#?}"
        );
    }
}
