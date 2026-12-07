//! Excludes after #364's review: an exclude that matches only ignoring case says so, a job's
//! exclude that overlaps its group's isn't called a typo, and the `!` error outside a job's
//! inputs doesn't suggest the `{ include, exclude }` form, which only inputs have.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

fn cigen(dir: &Path, args: &[&str]) -> (bool, String) {
    let output = support::cigen()
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn project(groups: &str, inputs: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github\n{groups}workflows:\n  ci:\n    jobs:\n      check:\n        image: ubuntu-latest\n        inputs: {inputs}\n        steps:\n          - run: make\n"
        ),
    )
    .write("src/main.rs", "fn main() {}\n")
    .write("docs/guide.md", "# guide\n")
    .write("docs/api.md", "# api\n");
    repo.commit("tree");
    repo
}

#[test]
fn an_exclude_that_matches_only_ignoring_case_says_so() {
    let repo = project("", "{ include: ['**'], exclude: ['Docs/**'] }");
    let (ok, err) = cigen(repo.path(), &["validate"]);
    assert!(ok, "{err}");
    assert!(
        err.contains("exclude `Docs/**` (in inputs) removes nothing, but ignoring case it matches `docs/api.md` and 1 more"),
        "{err}"
    );
    assert!(!err.contains("a typo or a stale path"), "{err}");
}

#[test]
fn a_jobs_exclude_that_overlaps_its_groups_is_no_typo() {
    let groups = "input_groups:\n  core: { include: ['**'], exclude: ['docs/**'] }\n";
    let repo = project(groups, "{ include: ['@core'], exclude: ['docs/guide.md'] }");
    let (ok, err) = cigen(repo.path(), &["validate"]);
    assert!(ok, "{err}");
    assert!(!err.contains("removes nothing"), "{err}");
}

#[test]
fn the_bang_error_outside_inputs_names_no_mapping() {
    let repo = project("unclaimed: ['!docs/**']\n", "['**']");
    let (ok, err) = cigen(repo.path(), &["validate"]);
    assert!(!ok, "{err}");
    assert!(err.contains("a glob can't leave files out"), "{err}");
    assert!(!err.contains("include: [...]"), "{err}");
    let (ok, err) = cigen(repo.path(), &["hash", "--pattern", "!docs/**"]);
    assert!(!ok, "{err}");
    assert!(!err.contains("include: [...]"), "{err}");
}

#[test]
fn the_bang_error_in_inputs_still_suggests_an_exclude() {
    let repo = project("", "['**', '!docs/**']");
    let (ok, err) = cigen(repo.path(), &["validate"]);
    assert!(!ok, "{err}");
    assert!(
        err.contains("write the inputs as `{ include: [...], exclude: ['docs/**'] }`"),
        "{err}"
    );
}
