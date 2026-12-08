//! A template's `inputs` and its job's join whichever form each is written in (#436): a list and
//! `{ include, exclude }` join into one `{ include, exclude }`, the includes and the excludes each
//! in order, so a job that extends a template can still leave files out, and a template can
//! leave files out of every job that extends it.

mod support;

use support::fixture_repo::FixtureRepo;

fn config(template_inputs: &str, job_inputs: &str) -> String {
    format!(
        "provider: github
input_groups:
  examples:
    include: ['examples/**']
    exclude: ['examples/**/*.md']
templates:
  node:
    image: ubuntu-latest
    inputs: {template_inputs}
workflows:
  ci:
    jobs:
      test:
        extends: node
        inputs: {job_inputs}
        steps: [{{ run: make test }}]
"
    )
}

fn repo(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("package.json", "{}\n")
        .write("tests/a.ts", "a\n")
        .write("tests/notes.md", "notes\n")
        .write("examples/b.ts", "b\n")
        .write("examples/README.md", "readme\n");
    repo.commit("initial");
    repo
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .last()
        .unwrap()
        .to_string()
}

/// Whether changing `path` moves the job's hash.
fn moves(repo: &FixtureRepo, path: &str) -> bool {
    let before = hash(repo);
    let changed = if path.ends_with(".json") {
        "{ \"changed\": true }\n"
    } else {
        "changed\n"
    };
    repo.write(path, changed);
    repo.commit(&format!("change {path}"));
    hash(repo) != before
}

#[test]
fn a_job_that_extends_a_template_can_still_exclude() {
    let repo = repo(&config(
        "['package.json']",
        "{ include: ['@examples', 'tests/**'], exclude: ['**/*.md'] }",
    ));
    assert!(moves(&repo, "package.json"), "the template's include");
    assert!(moves(&repo, "tests/a.ts"), "the job's include");
    assert!(moves(&repo, "examples/b.ts"), "the group's include");
    assert!(!moves(&repo, "tests/notes.md"), "the job's exclude");
    assert!(!moves(&repo, "examples/README.md"), "the group's exclude");
}

#[test]
fn a_templates_exclude_applies_to_the_jobs_list() {
    let repo = repo(&config(
        "{ include: ['package.json'], exclude: ['**/*.md'] }",
        "['tests/**']",
    ));
    assert!(moves(&repo, "package.json"), "the template's include");
    assert!(moves(&repo, "tests/a.ts"), "the job's include");
    assert!(!moves(&repo, "tests/notes.md"), "the template's exclude");
}

#[test]
fn both_forms_join_their_includes_and_excludes() {
    let repo = repo(&config(
        "{ include: ['package.json'], exclude: ['tests/notes.md'] }",
        "{ include: ['tests/**', 'examples/**'], exclude: ['examples/README.md'] }",
    ));
    assert!(moves(&repo, "tests/a.ts"));
    assert!(moves(&repo, "examples/b.ts"));
    assert!(!moves(&repo, "tests/notes.md"), "the template's exclude");
    assert!(!moves(&repo, "examples/README.md"), "the job's exclude");
}
