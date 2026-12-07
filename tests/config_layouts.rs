//! One schema, two layouts: `cigen.yml`, or the same document split into files under `.cigen/`.

mod support;

use cigen::schema::JobMatrix;
use std::fs;
use std::path::Path;
use tempfile::tempdir;

const SINGLE_FILE: &str = r#"
provider: github
input_groups:
  rust:
    - "src/**/*.rs"
    - "@manifests"
  manifests:
    - Cargo.toml
commands:
  greet:
    steps:
      - run: echo hello
workflows:
  ci:
    github:
      permissions:
        contents: read
    jobs:
      fmt:
        image: rust:latest
        inputs:
          - "@rust"
        steps:
          - run: cargo fmt --check
      build/compile:
        image: rust:latest
        steps:
          - run: cargo build
      build/test:
        needs: [compile]
        image: rust:latest
        github:
          timeout-minutes: 30
        steps:
          - run: cargo test
"#;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// The same config as SINGLE_FILE, split into files.
fn write_split(root: &Path) {
    let dir = root.join(".cigen");
    write(&dir.join("config.yml"), "provider: github\n");
    write(
        &dir.join("config/input_groups.yml"),
        "input_groups:\n  rust:\n    - \"src/**/*.rs\"\n    - \"@manifests\"\n  manifests:\n    - Cargo.toml\n",
    );
    write(
        &dir.join("commands/greet.yml"),
        "steps:\n  - run: echo hello\n",
    );
    write(
        &dir.join("workflows/ci/config.yml"),
        "github:\n  permissions:\n    contents: read\n",
    );
    let jobs = dir.join("workflows/ci/jobs");
    write(
        &jobs.join("fmt.yml"),
        "image: rust:latest\ninputs:\n  - \"@rust\"\nsteps:\n  - run: cargo fmt --check\n",
    );
    write(
        &jobs.join("build/compile.yml"),
        "image: rust:latest\nsteps:\n  - run: cargo build\n",
    );
    write(
        &jobs.join("build/test.yml"),
        "needs: [compile]\nimage: rust:latest\ngithub:\n  timeout-minutes: 30\nsteps:\n  - run: cargo test\n",
    );
}

fn load_error(text: &str) -> String {
    format!("{:#}", cigen::config::from_str(text).unwrap_err())
}

#[test]
fn both_layouts_load_the_same_config() {
    let single = tempdir().unwrap();
    write(&single.path().join("cigen.yml"), SINGLE_FILE);
    let split = tempdir().unwrap();
    write_split(split.path());

    let from_file = cigen::config::load(&single.path().join("cigen.yml")).unwrap();
    let from_dir = cigen::config::load(&split.path().join(".cigen")).unwrap();
    assert_eq!(from_file, from_dir);

    let test = &from_file.jobs["build/test"];
    assert_eq!(test.needs, vec!["build/compile"], "sibling needs resolve");
    assert_eq!(test.stage.as_deref(), Some("build"));
    assert!(test.provider_block("github").is_some());
    assert!(test.provider_block("circleci").is_none());
    assert_eq!(
        from_file.input_group_patterns("rust").unwrap(),
        vec!["src/**/*.rs", "Cargo.toml"],
        "nested groups expand"
    );
}

#[test]
fn both_layouts_hash_the_same() {
    let hash = |root: &Path| {
        write(&root.join("src/lib.rs"), "pub fn one() {}\n");
        write(&root.join("Cargo.toml"), "[package]\nname = \"demo\"\n");
        let status = cigen_mockci::git::command()
            .args(["init", "-q"])
            .current_dir(root)
            .status()
            .unwrap();
        assert!(status.success());
        let status = cigen_mockci::git::command()
            .args(["add", "."])
            .current_dir(root)
            .status()
            .unwrap();
        assert!(status.success());
        let output = support::cigen()
            .current_dir(root)
            .args(["hash", "--job", "fmt"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let single = tempdir().unwrap();
    write(&single.path().join("cigen.yml"), SINGLE_FILE);
    let split = tempdir().unwrap();
    write_split(split.path());
    assert_eq!(hash(single.path()), hash(split.path()));
}

#[test]
fn having_both_layouts_is_an_error() {
    let dir = tempdir().unwrap();
    write(&dir.path().join("cigen.yml"), SINGLE_FILE);
    write_split(dir.path());
    for result in [
        cigen::config::find(dir.path())
            .map(|_| ())
            .map_err(cigen::config::ConfigErrors::from),
        cigen::config::load(&dir.path().join("cigen.yml")).map(|_| ()),
        cigen::config::load(&dir.path().join(".cigen")).map(|_| ()),
    ] {
        let error = result.unwrap_err().to_string();
        assert!(error.contains("both cigen.yml and .cigen/"), "{error}");
    }
}

/// A `.cigen/` holding only templates is config too: `cigen.yml` would silently ignore them.
#[test]
fn a_cigen_templates_dir_beside_cigen_yml_is_a_second_layout() {
    let dir = tempdir().unwrap();
    write(&dir.path().join("cigen.yml"), SINGLE_FILE);
    write(&dir.path().join(".cigen/templates/slow.yml"), "image: x\n");
    let error = cigen::config::find(dir.path()).unwrap_err().to_string();
    assert!(error.contains("both cigen.yml and .cigen/"), "{error}");
}

#[test]
fn a_cigen_dir_of_ci_state_beside_cigen_yml_is_not_a_second_layout() {
    // Generated CI steps keep the cigen binary and caches in `.cigen/`.
    let dir = tempdir().unwrap();
    write(&dir.path().join("cigen.yml"), SINGLE_FILE);
    write(&dir.path().join(".cigen/bin/cigen"), "");
    write(&dir.path().join(".cigen/cache/file-hashes.json"), "{}");
    assert_eq!(
        cigen::config::find(dir.path()).unwrap(),
        dir.path().join("cigen.yml")
    );
    cigen::config::load(&dir.path().join("cigen.yml")).unwrap();
}

#[test]
fn a_key_defined_in_two_files_is_an_error() {
    let dir = tempdir().unwrap();
    write_split(dir.path());
    write(
        &dir.path().join(".cigen/config/more.yml"),
        "input_groups:\n  docs: [docs/**]\n  rust: [lib/**]\n",
    );
    let error = cigen::config::load(&dir.path().join(".cigen"))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("`input_groups.rust` is defined in both"),
        "{error}"
    );
}

#[test]
fn unknown_keys_name_the_file_and_suggest_a_fix() {
    let dir = tempdir().unwrap();
    write_split(dir.path());
    write(
        &dir.path().join(".cigen/workflows/ci/jobs/lint.yml"),
        "image: rust:latest\nstpes:\n  - run: cargo clippy\n",
    );
    let error = format!(
        "{:#}",
        cigen::config::load(&dir.path().join(".cigen")).unwrap_err()
    );
    assert!(error.contains("jobs/lint.yml"), "{error}");
    assert!(error.contains("workflows.ci.jobs.lint.stpes"), "{error}");
    assert!(error.contains("did you mean `steps`?"), "{error}");
}

#[test]
fn provider_only_keys_must_be_in_a_provider_block() {
    let error = load_error(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        strategy: {}\n",
    );
    assert!(error.contains("move it into a `github:` block"), "{error}");

    let error = load_error(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        resource_class: large\n",
    );
    assert!(
        error.contains("move it into a `circleci:` block"),
        "{error}"
    );

    let error = load_error("provider: github\njobs:\n  test: {}\n");
    assert!(error.contains("unknown key `jobs`"), "{error}");
}

#[test]
fn renamed_keys_say_what_they_are_called_now() {
    let error = load_error(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        source_files: [src/**]\n",
    );
    assert!(error.contains("`source_files` is now `inputs`"), "{error}");
    let error = load_error("provider: github-actions\n");
    assert!(error.contains("Use `github`"), "{error}");
}

#[test]
fn job_ids_are_unique_across_workflows() {
    let error = load_error(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test: {}\n  nightly:\n    jobs:\n      test: {}\n",
    );
    assert!(error.contains("job id `test`"), "{error}");
}

#[test]
fn input_group_cycles_are_errors() {
    let error = load_error("provider: github\ninput_groups:\n  a: [\"@b\"]\n  b: [\"@a\"]\n");
    assert!(error.contains("cycle"), "{error}");
    let error = load_error(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: [\"@missing\"]\n",
    );
    assert!(error.contains("@missing"), "{error}");
}

#[test]
fn needs_must_name_a_job() {
    let error = load_error(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        needs: [setup]\n",
    );
    assert!(error.contains("setup"), "{error}");
}

#[test]
fn matrix_dimensions_parse() {
    let config = cigen::config::from_str(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        matrix:\n          ruby: [\"3.2\", \"3.3\"]\n          node: [\"18\", \"20\"]\n",
    )
    .unwrap();
    let Some(JobMatrix::Dimensions(dimensions)) = &config.jobs["test"].matrix else {
        panic!("expected a matrix of dimensions");
    };
    assert_eq!(dimensions.keys().collect::<Vec<_>>(), vec!["node", "ruby"]);
}
