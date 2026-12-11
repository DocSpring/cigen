//! #648: a job a `.star` file builds hashes by what it resolves to, like any job. A change to a
//! helper or a file it reads moves exactly the jobs whose definition changed, and hashing in a
//! sparse checkout, which leaves those files out, gives the hash a full checkout gives.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::partial_clone::{PartialClone, git, serve};

/// An invented project: two jobs a helper builds, one of them from a list of browsers.
const ENTRY: &str = r#"
load("//lib/jobs.star", "build", "e2e")

build()
e2e(yaml.decode(repo.read("e2e/browsers.yml"))["browsers"])
"#;

const HELPERS: &str = r#"
def build():
    cigen.job("ci", "build", image = "node:latest", steps = [{"run": "npm run build"}])

def e2e(browsers):
    cigen.job("ci", "e2e", image = "node:latest", steps = [{"run": "e2e " + " ".join(browsers)}])
"#;

fn origin() -> FixtureRepo {
    let origin = FixtureRepo::new();
    origin
        .write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/jobs.star", ENTRY)
        .write(".cigen/lib/jobs.star", HELPERS)
        .write(
            "e2e/browsers.yml",
            "browsers: [chrome, firefox]\n# reviewed\n",
        );
    serve(&origin);
    origin.commit("initial");
    origin
}

fn cigen(dir: &Path, args: &[&str]) -> String {
    let output = support::cigen()
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The job's hash in a full checkout and in a sparse one holding only `.cigen/`, which agree:
/// the file the entry reads comes from git.
fn hash(origin: &FixtureRepo, job: &str) -> String {
    let full = PartialClone::new(origin, &["/*"], false);
    let sparse = PartialClone::new(origin, &["/.cigen/"], true);
    assert!(!sparse.path().join("e2e/browsers.yml").exists());
    let hash = cigen(&full.path(), &["hash", "--job", job]);
    assert_eq!(
        hash,
        cigen(&sparse.path(), &["hash", "--job", job]),
        "full and sparse"
    );
    hash
}

fn edit(origin: &FixtureRepo, path: &str, contents: &str) {
    origin.write(path, contents);
    git(origin.path(), &["add", "--all"]);
    origin.commit("edit");
}

#[test]
fn a_helper_change_moves_only_the_job_it_changes() {
    let origin = origin();
    let (build, e2e) = (hash(&origin, "build"), hash(&origin, "e2e"));

    edit(
        &origin,
        ".cigen/lib/jobs.star",
        &HELPERS.replace("\"e2e \"", "\"e2e --retries 2 \""),
    );
    assert_eq!(hash(&origin, "build"), build, "build is the same job");
    assert_ne!(hash(&origin, "e2e"), e2e, "e2e runs something else");
}

#[test]
fn a_read_file_moves_the_job_only_when_the_job_changes() {
    let origin = origin();
    let e2e = hash(&origin, "e2e");

    // A comment: the job resolves the same, so it reruns nothing.
    edit(
        &origin,
        "e2e/browsers.yml",
        "browsers: [chrome, firefox]\n# reviewed again\n",
    );
    assert_eq!(hash(&origin, "e2e"), e2e);

    edit(
        &origin,
        "e2e/browsers.yml",
        "browsers: [chrome, firefox, webkit]\n",
    );
    assert_ne!(hash(&origin, "e2e"), e2e, "a new browser runs the job");
}
