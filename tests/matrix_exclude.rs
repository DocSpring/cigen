//! A cigen `matrix:` with `exclude` (#457): each entry drops the combinations whose keys all have
//! the values it gives, as GitHub's `strategy.matrix.exclude` does. The rest are instances as
//! before, each hashed on its own. A misspelt key or value, an empty entry, `include`, or an
//! `exclude` that leaves nothing is refused with a message that says so.

mod support;

use support::fixture_repo::FixtureRepo;

const MATRIX: &str = "suite: [api, web]
          store: [postgres, sqlite]
          clickhouse: ['25.12.5', '26.8.34']";

fn repo(provider: &str, matrix: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: {provider}
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        matrix:
          {matrix}
        inputs: ['src/${{{{ matrix.suite }}}}/**']
        steps:
          - run: sh scripts/test.sh
"
        ),
    )
    .write("scripts/test.sh", "echo testing\n")
    .write("src/api/a.rs", "api\n")
    .write("src/web/a.rs", "web\n");
    repo.commit("initial");
    repo
}

fn cigen(repo: &FixtureRepo, args: &[&str]) -> (bool, String) {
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
    (output.status.success(), said)
}

fn hash(repo: &FixtureRepo, entry: &str) -> (bool, String) {
    let (ok, said) = cigen(repo, &["hash", "--job", "test", "--matrix", entry]);
    (ok, said.lines().last().unwrap_or_default().to_string())
}

const EXCLUDE: &str =
    "\n          exclude:\n            - { store: postgres, clickhouse: '26.8.34' }";

#[test]
fn an_excluded_combination_is_no_instance() {
    for provider in ["github", "circleci"] {
        let repo = repo(provider, &format!("{MATRIX}{EXCLUDE}"));
        let (ok, said) = cigen(&repo, &["generate"]);
        assert!(ok, "{provider}: {said}");
        let file = if provider == "github" {
            ".github/workflows/ci.yml"
        } else {
            ".circleci/config.yml"
        };
        let generated = std::fs::read_to_string(repo.path().join(file)).unwrap();
        for suite in ["api", "web"] {
            for kept in [
                format!("test-25_12_5-postgres-{suite}"),
                format!("test-25_12_5-sqlite-{suite}"),
                format!("test-26_8_34-sqlite-{suite}"),
            ] {
                assert!(generated.contains(&kept), "{provider}: {kept}\n{generated}");
            }
            let gone = format!("test-26_8_34-postgres-{suite}");
            assert!(
                !generated.contains(&gone),
                "{provider}: {gone}\n{generated}"
            );
        }
    }
}

#[test]
fn a_kept_instance_hashes_as_before_and_an_excluded_one_has_no_hash() {
    let kept = r#"{"suite":"api","store":"postgres","clickhouse":"25.12.5"}"#;
    let plain = repo("github", MATRIX);
    let filtered = repo("github", &format!("{MATRIX}{EXCLUDE}"));
    let (ok, before) = hash(&filtered, kept);
    assert!(ok, "{before}");
    assert_eq!(hash(&plain, kept), (true, before.clone()));
    filtered.write("src/api/a.rs", "api 2\n");
    filtered.commit("api");
    assert_ne!(hash(&filtered, kept).1, before, "the instance's input");
    let (ok, said) = hash(
        &filtered,
        r#"{"suite":"api","store":"postgres","clickhouse":"26.8.34"}"#,
    );
    assert!(!ok, "{said}");
}

#[test]
fn a_matrix_cigen_cant_read_is_refused_naming_why() {
    for (matrix, why) in [
        (
            format!("{MATRIX}\n          exclude:\n            - {{ stores: postgres }}"),
            "`exclude` names `stores`, which isn't a key of the matrix (its keys: clickhouse, store, suite)",
        ),
        (
            format!("{MATRIX}\n          exclude:\n            - {{ store: mysql }}"),
            "`exclude` gives `store` the value `mysql`, which isn't one of its values (postgres, sqlite)",
        ),
        (
            format!("{MATRIX}\n          exclude:\n            - {{}}"),
            "an `exclude` entry is empty",
        ),
        (
            format!("{MATRIX}\n          exclude: postgres"),
            "`exclude` takes a list of entries",
        ),
        (
            format!("{MATRIX}\n          include:\n            - {{ store: mysql }}"),
            "`include` isn't supported in a cigen `matrix:`",
        ),
        (
            "store: [postgres]\n          exclude:\n            - { store: postgres }".to_string(),
            "its matrix's `exclude` entries exclude every combination",
        ),
        (
            "store: postgres".to_string(),
            "matrix key `store` takes a list of values",
        ),
        // YAML reads 1.10 as 1.1, which would exclude `'1.1'` and keep `'1.10'`.
        (
            "store: ['1.1', '1.10']\n          exclude:\n            - { store: 1.10 }".to_string(),
            "`exclude` value 1.1 for `store` is a number with a fraction",
        ),
        (
            "store: []\n          exclude:\n            - { store: x }".to_string(),
            "matrix key `store` has no values",
        ),
    ] {
        let (ok, said) = cigen(&repo("github", &matrix), &["validate"]);
        assert!(!ok && said.contains(why), "{matrix}: {said}");
    }
}

/// A job that needs the matrix job hashes its instances, so changing `exclude` moves its hash.
#[test]
fn a_needing_jobs_hash_moves_with_exclude() {
    let report = |matrix: &str| {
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
          {matrix}
        inputs: ['src/**']
        steps:
          - run: sh scripts/test.sh
      report:
        image: ubuntu-latest
        needs: [test]
        inputs: ['src/**']
        steps:
          - run: sh scripts/test.sh
"
            ),
        )
        .write("scripts/test.sh", "echo testing\n")
        .write("src/a.rs", "a\n");
        repo.commit("initial");
        let (ok, said) = cigen(&repo, &["hash", "--job", "report"]);
        assert!(ok, "{said}");
        said.lines().last().unwrap().to_string()
    };
    let one = report(&format!("{MATRIX}{EXCLUDE}"));
    let other = report(&format!(
        "{MATRIX}\n          exclude:\n            - {{ store: sqlite, clickhouse: '26.8.34' }}"
    ));
    assert_ne!(one, other);
    assert_eq!(one, report(&format!("{MATRIX}{EXCLUDE}")));
}
