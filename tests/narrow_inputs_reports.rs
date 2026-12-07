//! What `toolchains` reports (#338): `cigen explain`'s line per toolchain, the config errors,
//! the hash moving when the key is set and staying when it isn't, and the inferred default
//! (`narrow_inputs`), which was dropped, refused as an unknown key.

mod support;

use support::fixture_repo::FixtureRepo;
use support::validate::validate;

fn repo(job: &str, command: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!("image: ubuntu-latest\ninputs: \"src/**\"\n{job}steps:\n  - run: {command}\n"),
        )
        .write("yarn.lock", "# yarn\n")
        .write("Gemfile.lock", "GEM\n")
        .write("bin/rails", "#!/bin/sh\necho rails\n")
        .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    repo
}

fn cigen(repo: &FixtureRepo, args: &[&str]) -> (String, String) {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn explain_says_for_each_toolchain_whether_it_is_hashed_and_why() {
    let repo = repo("toolchains: [ruby]\n", "bin/rails test && yarn build");
    let (explained, _) = cigen(&repo, &["explain", "test", "--config", ".cigen"]);
    for line in [
        "Toolchains (root lockfiles and pins added to the hash; a file `inputs` or a step names is hashed anyway):",
        "  ruby: added, the job's `toolchains`",
        "  node: added, `yarn` in a step",
        "  rust: not added, narrowed away: no module, `toolchains` entry or command of the job names it",
    ] {
        assert!(explained.contains(line), "{line}\n{explained}");
    }
    assert!(explained.contains("yarn.lock (lockfile)"), "{explained}");
    // A job that doesn't narrow says nothing about toolchains.
    let plain = self::repo("", "bin/rails test");
    let (explained, _) = cigen(&plain, &["explain", "test", "--config", ".cigen"]);
    assert!(!explained.contains("Toolchains"), "{explained}");
}

#[test]
fn setting_the_key_changes_the_hash() {
    let hash = |job: &str| {
        cigen(
            &repo(job, "yarn test"),
            &["hash", "--job", "test", "--config", ".cigen"],
        )
        .0
    };
    assert_ne!(hash(""), hash("toolchains: [ruby]\n"));
    assert_ne!(
        hash("toolchains: [ruby]\n"),
        hash("toolchains: [ruby, node]\n")
    );
}

/// A job without the key hashes what it did before `toolchains` existed: every lockfile, and
/// no `toolchains` entry in what the hash covers, so its hash doesn't move.
#[test]
fn without_the_key_the_hashed_inputs_are_unchanged() {
    let repo = repo("", "yarn test");
    let (json, _) = cigen(
        &repo,
        &["explain", "test", "--format", "json", "--config", ".cigen"],
    );
    assert!(!json.contains("\"toolchains\""), "{json}");
    for lockfile in ["yarn.lock", "Gemfile.lock"] {
        assert!(json.contains(lockfile), "{lockfile}\n{json}");
    }
}

/// The inferred default was dropped (#348): the keys are unknown, so a config that still sets
/// them fails rather than hashing every toolchain while reading as if it narrowed.
#[test]
fn the_dropped_narrow_inputs_key_is_refused() {
    let top = "provider: github\nnarrow_inputs: true\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
               image: ubuntu-latest\n        steps:\n          - run: make\n";
    assert!(!validate(top).0);
    assert!(!validate(&config("        narrow_inputs: true\n")).0);
}

fn config(job: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n\
         {job}        steps:\n          - run: make\n"
    )
}

#[test]
fn a_toolchain_cigen_does_not_know_is_refused() {
    let (passed, errors) = validate(&config("        toolchains: [rubby]\n"));
    assert!(!passed);
    assert!(
        errors.iter().any(
            |(code, _, text)| code == "invalid_value" && text.contains("the toolchain `rubby`")
        ),
        "{errors:#?}"
    );
}

/// An empty or null list would read as a statement and narrow nothing.
#[test]
fn an_empty_or_null_list_is_refused() {
    for job in [
        "        toolchains: []\n",
        "        toolchains:\n",
        "        toolchains: null\n",
    ] {
        assert!(!validate(&config(job)).0, "{job}");
    }
}

/// The order of the list changes nothing the job hashes, so it doesn't rerun the job.
#[test]
fn reordering_the_list_keeps_the_hash() {
    let hash = |job: &str| {
        cigen(
            &repo(job, "yarn test"),
            &["hash", "--job", "test", "--config", ".cigen"],
        )
        .0
    };
    assert_eq!(
        hash("toolchains: [node, go]\n"),
        hash("toolchains: [go, node]\n")
    );
}
