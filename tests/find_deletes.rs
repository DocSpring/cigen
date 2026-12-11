//! A step that prunes the checkout by deleting what `find` finds (#434): `find … -exec rm -rf
//! {} +`, or `find … -print0 | xargs -0 rm -rf`. `rm` runs nothing it's given and deleting
//! can't add a read, so the job still skips, and its hash still moves with what it runs.

mod support;

use support::fixture_repo::FixtureRepo;

const FIND: &str = "find examples -mindepth 1 -maxdepth 1 -type d ! -name ${{ matrix.example }}";

/// Each form the strict reader accepts.
fn forms() -> [String; 4] {
    [
        format!("{FIND} -exec rm -rf -- {{}} +"),
        format!("{FIND} -name '[a-z]*' -exec rm -rf {{}} +"),
        format!("{FIND} -execdir rm -r '{{}}' ';'"),
        format!("{FIND} -print0 | xargs -0 rm -rf --"),
    ]
}

fn repo(prune: &str) -> FixtureRepo {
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
          example: [web, cli]
        inputs: ['examples/${{{{ matrix.example }}}}/**', 'tests/**']
        steps:
          - run: \"{prune}\"
          - run: sh scripts/test.sh
"
        ),
    )
    .write("scripts/test.sh", "echo testing\n")
    .write("examples/web/index.js", "web\n")
    .write("examples/cli/index.js", "cli\n")
    .write("tests/a.js", "a\n");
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
        &["hash", "--job", "test", "--matrix", r#"{"example":"web"}"#],
    );
    said.lines().last().unwrap().to_string()
}

#[test]
fn a_job_that_prunes_with_find_can_skip() {
    for prune in forms() {
        let said = run(&repo(&prune), &["validate"]);
        assert!(
            !(said.contains("never skips") || said.contains(support::REFUSED))
                && !said.contains("always runs"),
            "{prune}: {said}"
        );
    }
}

#[test]
fn its_hash_moves_with_the_script_it_runs_and_its_inputs() {
    for prune in forms() {
        let repo = repo(&prune);
        let first = hash(&repo);
        repo.write("scripts/test.sh", "echo testing again\n");
        repo.commit("script");
        let second = hash(&repo);
        assert_ne!(first, second, "{prune}: the script the job runs");
        repo.write("examples/web/index.js", "web 2\n");
        repo.commit("example");
        assert_ne!(second, hash(&repo), "{prune}: the matrix entry's example");
    }
}

/// A delete that reaches outside where it starts, or runs another program, still costs the job
/// its skips.
#[test]
fn any_other_delete_still_never_skips() {
    for prune in [
        "find .. -mindepth 1 -maxdepth 1 -type d -exec rm -rf -- {} +",
        "find examples -exec sh {} +",
        "cat list | xargs rm -rf",
    ] {
        let said = run(&repo(prune), &["validate"]);
        assert!(said.contains(support::REFUSED), "{prune}: {said}");
    }
}
