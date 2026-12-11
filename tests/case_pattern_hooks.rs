//! Two steps the strict reader read though they change what runs (#499): a `case` pattern's
//! command substitution, which bash runs to expand the pattern, and a redirection into `.git`
//! (or another directory that configures a program), which changes what a later git command
//! runs. A job with either step never skips.

mod support;

use support::fixture_repo::FixtureRepo;

fn validate(step: &str) -> String {
    run(&repo(step), &["validate"])
}

fn repo(step: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        inputs: ['src/**']
        steps:
          - run: '{step}'
          - run: sh scripts/test.sh
"
        ),
    )
    .write("scripts/test.sh", "echo testing\n")
    .write("scripts/gen.sh", "echo a\n")
    .write("src/a.rs", "a\n");
    repo.commit("initial");
    repo
}

fn run(repo: &FixtureRepo, args: &[&str]) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(args)
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    // A step cigen refuses fails under `strict_inputs`: the job can't skip.
    assert!(
        output.status.success() || said.contains(support::REFUSED),
        "{args:?}: {output:?}"
    );
    said
}

#[test]
fn a_case_pattern_that_runs_a_command_never_skips() {
    for step in [
        "case x in $(sh $S)) :;; esac",
        "case x in a | $(bash \"$X\")) :;; esac",
    ] {
        let said = validate(step);
        assert!(said.contains(support::REFUSED), "{step}: {said}");
    }
}

#[test]
fn a_write_into_a_config_directory_never_skips() {
    for step in [
        "echo x > .git/hooks/pre-commit",
        "echo x >> .git/config",
        "printf x | tee .husky/pre-push",
        "echo x > .cargo/config.toml",
    ] {
        let said = validate(step);
        assert!(said.contains(support::REFUSED), "{step}: {said}");
    }
}

/// The plain forms beside them are still read.
#[test]
fn a_plain_case_and_a_log_write_still_skip() {
    for step in ["case x in a | b) :;; esac", "echo x > build.log"] {
        let said = validate(step);
        assert!(
            !(said.contains("never skips") || said.contains(support::REFUSED)),
            "{step}: {said}"
        );
    }
}

/// A script a pattern runs is the job's to hash: changing it moves the hash.
#[test]
fn a_script_a_case_pattern_runs_moves_the_hash() {
    let repo = repo("case x in a | $(sh scripts/gen.sh)) :;; esac");
    let hash = |repo: &FixtureRepo| {
        let said = run(repo, &["hash", "--job", "test"]);
        said.lines().last().unwrap().to_string()
    };
    let before = hash(&repo);
    repo.write("scripts/gen.sh", "echo b\n");
    repo.commit("gen");
    assert_ne!(before, hash(&repo));
}
