//! A `${{ }}` expression holding `&&` or `||` in a run line (#467): GitHub replaces the
//! expression's text before the shell runs, so its operators never reach the shell. Read as
//! shell operators, they split the line at the wrong places, and the job never skipped. Each
//! expression is one word, ending where the #255 scanner says (a `}}` in a string literal
//! doesn't end it).

mod support;

use support::fixture_repo::FixtureRepo;

const LINE: &str = "sh scripts/test.sh --shard=${{ matrix.shard }}/${{ matrix.of }} \
                    ${{ matrix.project == 'webkit' && '--workers=1' || '' }}";

fn repo(line: &str) -> FixtureRepo {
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
        matrix:
          project: [webkit, chromium]
          shard: [1, 2]
          of: [2]
        inputs: ['src/**']
        steps:
          - run: \"{line}\"
"
        ),
    )
    .write("scripts/test.sh", "echo testing\n")
    .write("src/lib.rs", "lib\n");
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

fn hash(repo: &FixtureRepo) -> String {
    let said = run(
        repo,
        &[
            "hash",
            "--job",
            "test",
            "--matrix",
            r#"{"project":"webkit","shard":"1","of":"2"}"#,
        ],
    );
    said.lines().last().unwrap().to_string()
}

#[test]
fn an_expression_with_operators_lets_the_job_skip() {
    for line in [
        LINE,
        // A `}}`, `&&` and `||` inside a string literal of the condition stay inside it.
        "sh scripts/test.sh ${{ format('{0}}} && x || y', matrix.project) == 'a' && '--a' || '--b' }}",
    ] {
        let repo = repo(line);
        let said = run(&repo, &["validate"]);
        assert!(
            !(said.contains("never skips") || said.contains(support::REFUSED)),
            "{line}: {said}"
        );
    }
}

/// An expression whose value cigen can't see still makes the job always run: it could hold
/// shell syntax.
#[test]
fn any_other_expression_still_never_skips() {
    let repo = repo(
        "sh scripts/test.sh ${{ matrix.project == 'webkit' && github.event.inputs.flags || '' }}",
    );
    let said = run(&repo, &["validate"]);
    assert!(said.contains(support::REFUSED), "{said}");
}

#[test]
fn the_script_it_runs_is_hashed() {
    let repo = repo(LINE);
    let first = hash(&repo);
    repo.write("scripts/test.sh", "echo testing again\n");
    repo.commit("script");
    assert_ne!(first, hash(&repo), "the script the line runs");
}

/// Only GitHub puts an expression's value in before the shell runs: on CircleCI, `${{ }}` is the
/// shell's text, which bash refuses, so the job never skips.
#[test]
fn circleci_still_never_skips() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: circleci
workflows:
  ci:
    jobs:
      test:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: \"sh ${{ c && 'scripts/a.sh' || 'scripts/b.sh' }}\"
",
    )
    .write("scripts/a.sh", "echo a\n")
    .write("scripts/b.sh", "echo b\n")
    .write("src/lib.rs", "lib\n");
    repo.commit("initial");
    let said = run(&repo, &["validate"]);
    assert!(said.contains(support::REFUSED), "{said}");
}

/// A GitHub `strategy.matrix`'s instances and the literals share one limit of 64 reads of a
/// step: two instances leave each 32, so five two-way conditionals are read and six aren't. (A
/// cigen `matrix:` makes each instance a job of its own, read on its own.)
#[test]
fn strategy_matrix_instances_and_literals_share_one_limit() {
    let config = |count: usize| {
        format!(
            "provider: github
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        github:
          strategy:
            matrix:
              os: [one, two]
        inputs: ['src/**']
        steps:
          - run: \"sh scripts/${{{{ matrix.os }}}}.sh {}\"
",
            "${{ github.ref == 'main' && '--a' || '--b' }} ".repeat(count)
        )
    };
    for (count, skips) in [(5, true), (6, false)] {
        let repo = FixtureRepo::new();
        repo.write("cigen.yml", &config(count))
            .write("scripts/one.sh", "echo one\n")
            .write("scripts/two.sh", "echo two\n")
            .write("src/lib.rs", "lib\n");
        repo.commit("initial");
        let said = run(&repo, &["validate"]);
        assert_eq!(
            !(said.contains("never skips") || said.contains(support::REFUSED)),
            skips,
            "{count}: {said}"
        );
    }
}
