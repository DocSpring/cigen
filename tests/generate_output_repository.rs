//! `cigen generate --output` above the project must be the repository's root (#444 review): CI
//! runs the generated steps from there, so an output between the two, or above the repository,
//! would name the project by a path that's wrong in CI's checkout. It's refused, naming the
//! repository's root as the fix, and nothing is written.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github
workflows:
  ci:
    jobs:
      build:
        image: ubuntu-latest
        inputs: ['src/**']
        steps: [{ run: make }]
";

fn generate(dir: &Path, output: &str) -> (bool, String) {
    let output = support::cigen()
        .current_dir(dir)
        .args([
            "generate",
            "--config",
            "packages/x/cigen.yml",
            "--output",
            output,
        ])
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.success(), said)
}

fn package(repo: &FixtureRepo) {
    repo.write("packages/x/cigen.yml", CONFIG)
        .write("packages/x/src/lib.rs", "lib\n");
}

#[test]
fn an_output_between_the_project_and_the_repository_is_refused() {
    let repo = FixtureRepo::new();
    package(&repo);
    repo.commit("initial");
    let (ok, said) = generate(repo.path(), "packages");
    assert!(!ok, "{said}");
    assert!(
        said.contains(
            "`--output packages` is above the project `packages/x`, but isn't the root of the \
             repository it's in (`.`)"
        ),
        "{said}"
    );
    assert!(said.contains("Use `--output .`"), "{said}");
    assert!(!repo.path().join("packages/.github").exists());
    // The repository's root is right.
    let (ok, said) = generate(repo.path(), ".");
    assert!(ok, "{said}");
}

#[test]
fn an_output_above_the_repository_is_refused() {
    let repo = FixtureRepo::new();
    package(&repo);
    repo.commit("initial");
    let (ok, said) = generate(repo.path(), "..");
    assert!(!ok, "{said}");
    assert!(said.contains("Use `--output .`"), "{said}");
    let parent = repo.path().parent().unwrap();
    assert!(!parent.join(".github").exists());
}

/// Outside git there's no checkout to be wrong about: it generates as before.
#[test]
fn outside_git_an_output_above_the_project_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("packages/x/src")).unwrap();
    std::fs::write(dir.path().join("packages/x/cigen.yml"), CONFIG).unwrap();
    std::fs::write(dir.path().join("packages/x/src/lib.rs"), "lib\n").unwrap();
    let (ok, said) = generate(dir.path(), "packages");
    assert!(ok, "{said}");
}
