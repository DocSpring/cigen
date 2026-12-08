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
    assert!(output.status.success(), "{args:?}: {output:?}");
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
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
        assert!(!said.contains("never skips"), "{line}: {said}");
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
    assert!(said.contains("never skips"), "{said}");
}

#[test]
fn the_script_it_runs_is_hashed() {
    let repo = repo(LINE);
    let first = hash(&repo);
    repo.write("scripts/test.sh", "echo testing again\n");
    repo.commit("script");
    assert_ne!(first, hash(&repo), "the script the line runs");
}
