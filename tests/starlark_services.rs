//! #951: a `.star` file registers a service with `cigen.service`, so a service's image can come
//! from a file the project also reads elsewhere (a database version file). The service is an
//! ordinary one from there: it reaches both providers' config, and a change to the file reruns
//! the jobs that use it and no other.

mod support;

use support::fixture_repo::FixtureRepo;

/// An invented project: `test` uses the `db` service, whose version is in `.db-version`, and
/// `lint` uses none. `{image}` is the jobs' image.
const ENTRY: &str = r#"
version = repo.read(".db-version").strip()
cigen.service("db", image = "postgres:" + version)
cigen.job("ci", "test", image = "{image}", services = ["db"], inputs = ["src/**", "test.sh"],
          steps = [{"run": "./test.sh"}])
cigen.job("ci", "lint", image = "{image}", inputs = ["src/**", "lint.sh"],
          steps = [{"run": "./lint.sh"}])
"#;

fn repo(provider: &str) -> FixtureRepo {
    let image = if provider == "circleci" {
        "cimg/base:current"
    } else {
        "ubuntu-latest"
    };
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: {provider}\n"))
        .write(".cigen/ci.star", &ENTRY.replace("{image}", image))
        .write(".db-version", "16\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("test.sh", "exit 0\n")
        .write("lint.sh", "exit 0\n");
    repo.commit("initial");
    repo
}

fn cigen(repo: &FixtureRepo, args: &[&str]) -> std::process::Output {
    support::cigen()
        .current_dir(repo.path())
        .args(args)
        .output()
        .unwrap()
}

fn hash(repo: &FixtureRepo, job: &str) -> String {
    let output = cigen(repo, &["hash", "--job", job]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The generated files under `dir`, concatenated in name order.
fn generated(repo: &FixtureRepo, dir: &str) -> String {
    let mut files: Vec<_> = std::fs::read_dir(repo.path().join(dir))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    files
        .iter()
        .map(|path| std::fs::read_to_string(path).unwrap())
        .collect()
}

#[test]
fn a_registered_service_reaches_both_providers() {
    let github = repo("github");
    github.generate();
    let workflows = generated(&github, ".github/workflows");
    assert!(workflows.contains("image: postgres:16"), "{workflows}");

    let circleci = repo("circleci");
    circleci.generate();
    let config = generated(&circleci, ".circleci");
    assert!(config.contains("image: postgres:16"), "{config}");
}

#[test]
fn a_change_to_the_version_file_reruns_only_the_jobs_using_the_service() {
    let repo = repo("github");
    let (test, lint) = (hash(&repo, "test"), hash(&repo, "lint"));

    repo.write(".db-version", "17\n");
    repo.commit("postgres 17");
    assert_ne!(
        hash(&repo, "test"),
        test,
        "test runs against another database"
    );
    assert_eq!(hash(&repo, "lint"), lint, "lint uses no service");

    // A change that doesn't change the image changes nothing that runs.
    repo.write(".db-version", "17\n\n");
    repo.commit("trailing line");
    let seventeen = hash(&repo, "test");
    repo.write(".db-version", "17\n");
    repo.commit("back");
    assert_eq!(hash(&repo, "test"), seventeen);
}

#[test]
fn a_service_in_yaml_and_a_star_file_is_defined_twice() {
    let repo = repo("github");
    repo.write(
        ".cigen/config.yml",
        "provider: github\nservices:\n  db:\n    image: postgres:15\n",
    );
    repo.commit("both");
    let output = cigen(&repo, &["validate"]);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("services.db"), "{text}");
    assert!(text.contains(".cigen/ci.star"), "{text}");
}

#[test]
fn a_service_needs_a_name() {
    let repo = repo("github");
    repo.write(
        ".cigen/ci.star",
        "cigen.service(\"\", image = \"postgres:16\")\n",
    );
    repo.commit("no name");
    let output = cigen(&repo, &["validate"]);
    let text = String::from_utf8_lossy(&output.stderr).to_string()
        + &String::from_utf8_lossy(&output.stdout);
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("a service name can't be empty"), "{text}");
}
