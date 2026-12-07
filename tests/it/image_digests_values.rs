//! Images filled in from a value outside the reference: a CircleCI pipeline value
//! (`postgres:<< pipeline.parameters.pg >>`) and a GitHub matrix entry (`${{ matrix.image }}`).
//! The filled-in tag resolves like any other, so moving it reruns the job; and a job's matrix
//! entry never fills in the images of a job it needs.

use crate::support;

use support::fixture_repo::FixtureRepo;

/// A `CIGEN_IMAGE_DIGESTS` file mapping each reference to its digest.
fn digests(dir: &std::path::Path, name: &str, map: &[(&str, &str)]) -> String {
    let path = dir.join(name);
    let map: serde_json::Map<String, serde_json::Value> = map
        .iter()
        .map(|(reference, digest)| (reference.to_string(), (*digest).into()))
        .collect();
    std::fs::write(&path, serde_json::to_string(&map).unwrap()).unwrap();
    format!("file://{}", path.display())
}

fn hash(repo: &FixtureRepo, digests: &str, args: &[&str]) -> String {
    let output = support::cigen()
        .args(["hash", "--job", "test"])
        .args(args)
        .current_dir(repo.path())
        .env("CIGEN_IMAGE_DIGESTS", digests)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    stdout.lines().last().unwrap().to_string()
}

/// A config of one workflow, `ci`, holding `jobs` (indented as under a top-level `jobs:`).
fn workflow(provider: &str, jobs: &str) -> String {
    let jobs: String = jobs.lines().map(|line| format!("    {line}\n")).collect();
    format!("provider: {provider}\nworkflows:\n  ci:\n    jobs:\n{jobs}")
}

const A: &str = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

#[test]
fn a_tag_from_a_pipeline_value_resolves_and_moving_it_reruns_the_job() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "{}services:\n  db:\n    image: 'postgres:<< pipeline.parameters.pg >>'\n",
            workflow(
                "circleci",
                "  test:\n    image: 'cimg/ruby:<< pipeline.parameters.ruby >>'\n    inputs: ['src/**']\n    \
                 services: [db]\n    steps:\n      - run: echo tested\n",
            )
        ),
    )
    .write("src/lib.rs", "one\n");
    // The config is one generate accepts.
    support::cigen()
        .arg("generate")
        .current_dir(repo.path())
        .assert()
        .success();
    repo.commit("initial");
    let dir = tempfile::tempdir().unwrap();
    let values = [
        "--pipeline-value",
        "pipeline.parameters.pg=16",
        "--pipeline-value",
        "pipeline.parameters.ruby=3.4.1",
        "--uses-pipeline-value",
        "test=pipeline.parameters.pg",
        "--uses-pipeline-value",
        "test=pipeline.parameters.ruby",
    ];
    let before = digests(
        dir.path(),
        "before.json",
        &[("postgres:16", A), ("cimg/ruby:3.4.1", A)],
    );
    let pg_moved = digests(
        dir.path(),
        "pg.json",
        &[("postgres:16", B), ("cimg/ruby:3.4.1", A)],
    );
    let ruby_moved = digests(
        dir.path(),
        "ruby.json",
        &[("postgres:16", A), ("cimg/ruby:3.4.1", B)],
    );
    let first = hash(&repo, &before, &values);
    assert_eq!(first, hash(&repo, &before, &values));
    assert_ne!(first, hash(&repo, &pg_moved, &values), "postgres:16 moved");
    assert_ne!(
        first,
        hash(&repo, &ruby_moved, &values),
        "cimg/ruby:3.4.1 moved"
    );
}

#[test]
fn a_needed_job_never_takes_the_dependents_matrix_entry() {
    let repo = FixtureRepo::new();
    let job = |name: &str, needs: &str| {
        format!(
            "  {name}:\n    image: ubuntu-latest\n    inputs: ['src/**']\n{needs}    github:\n      \
             container: '${{{{ matrix.image }}}}'\n      strategy:\n        matrix:\n          \
             image: [rust:1.90, rust:1.91]\n    steps:\n      - run: echo {name}\n"
        )
    };
    repo.write(
        "cigen.yml",
        &workflow(
            "github",
            &format!(
                "{}{}",
                job("build", ""),
                job("test", "    needs: [build]\n")
            ),
        ),
    )
    .write("src/lib.rs", "one\n");
    repo.commit("initial");
    let dir = tempfile::tempdir().unwrap();
    let before = digests(
        dir.path(),
        "before.json",
        &[("rust:1.90", A), ("rust:1.91", A)],
    );
    let moved = digests(
        dir.path(),
        "moved.json",
        &[("rust:1.90", A), ("rust:1.91", B)],
    );
    let entry = ["--matrix", r#"{"image":"rust:1.90"}"#];
    // `build` runs every entry, so `test`'s rust:1.90 entry depends on build's rust:1.91 too:
    // build's image can't be known from test's entry, so build's hash (and test's) runs every
    // time rather than taking rust:1.90 from test's entry.
    assert_ne!(
        hash(&repo, &before, &entry),
        hash(&repo, &moved, &entry),
        "a needed job's matrix image must not be filled from the dependent's entry"
    );
}

#[test]
fn moving_one_matrix_entrys_image_reruns_only_that_entry() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &workflow(
            "github",
            "  test:\n    image: ubuntu-latest\n    inputs: ['src/**']\n    github:\n      \
             container: '${{ matrix.image }}'\n      strategy:\n        matrix:\n          \
             image: [rust:1.90, rust:1.91]\n    steps:\n      - run: echo test\n",
        ),
    )
    .write("src/lib.rs", "one\n");
    repo.commit("initial");
    let dir = tempfile::tempdir().unwrap();
    let before = digests(
        dir.path(),
        "before.json",
        &[("rust:1.90", A), ("rust:1.91", A)],
    );
    let moved = digests(
        dir.path(),
        "moved.json",
        &[("rust:1.90", A), ("rust:1.91", B)],
    );
    let old = ["--matrix", r#"{"image":"rust:1.90"}"#];
    let new = ["--matrix", r#"{"image":"rust:1.91"}"#];
    assert_eq!(hash(&repo, &before, &old), hash(&repo, &moved, &old));
    assert_ne!(hash(&repo, &before, &new), hash(&repo, &moved, &new));
    assert_ne!(hash(&repo, &before, &old), hash(&repo, &before, &new));
}
