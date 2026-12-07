//! What `narrow_inputs` and `toolchains` report (#338): the warning naming each job the
//! top-level default leaves alone, `cigen explain`'s line per toolchain, the config errors, and
//! the hash moving when the key is set.

mod support;

use support::fixture_repo::FixtureRepo;
use support::validate::validate;

fn repo(top: &str, job: &str, command: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: github\n{top}"))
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
fn generate_names_each_job_the_top_level_default_leaves_alone() {
    let repo = repo("narrow_inputs: true\n", "", "bin/rails test");
    let (_, warnings) = cigen(&repo, &["generate", "--config", ".cigen"]);
    assert!(
        warnings.contains("`test` (it runs `bin/rails test`, which may start any tool)"),
        "{warnings}"
    );
    assert!(warnings.contains("`toolchains: [ruby]`"), "{warnings}");
    // A job that says so itself, or one cigen knows every command of, isn't named.
    for (job, command) in [
        ("toolchains: [ruby]\n", "bin/rails test"),
        ("", "yarn install"),
    ] {
        let repo = self::repo("narrow_inputs: true\n", job, command);
        let (_, warnings) = cigen(&repo, &["generate", "--config", ".cigen"]);
        assert!(!warnings.contains("narrow_inputs"), "{warnings}");
    }
}

#[test]
fn explain_says_for_each_toolchain_whether_it_is_hashed_and_why() {
    let repo = repo("", "toolchains: [ruby]\n", "bin/rails test && yarn build");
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
    let plain = self::repo("", "", "bin/rails test");
    let (explained, _) = cigen(&plain, &["explain", "test", "--config", ".cigen"]);
    assert!(!explained.contains("Toolchains"), "{explained}");
}

#[test]
fn setting_the_key_changes_the_hash() {
    let hash = |job: &str| {
        cigen(
            &repo("", job, "yarn test"),
            &["hash", "--job", "test", "--config", ".cigen"],
        )
        .0
    };
    assert_ne!(hash(""), hash("narrow_inputs: true\n"));
    assert_ne!(hash("narrow_inputs: true\n"), hash("toolchains: [ruby]\n"));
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

#[test]
fn toolchains_on_a_job_that_keeps_every_toolchain_is_refused() {
    let (passed, errors) = validate(&config(
        "        narrow_inputs: false\n        toolchains: [ruby]\n",
    ));
    assert!(!passed);
    assert!(
        errors
            .iter()
            .any(|(_, _, text)| text.contains("only a narrowed job uses")),
        "{errors:#?}"
    );
}
