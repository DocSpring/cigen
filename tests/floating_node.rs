//! A loose Node version (`22`, `lts/*`, an `engines.node` range) is resolved against Node's
//! release index when hashing, so a new release that the version takes in changes the job's hash
//! and the job runs (#115). The index is a `file://` directory here (`CIGEN_NODE_DIST_URL`).

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

fn config(provider: &str, params: &str) -> String {
    let image = if provider == "circleci" {
        "cimg/node:22.11.0"
    } else {
        "ubuntu-latest"
    };
    format!(
        "provider: {provider}
workflows:
  ci:
    jobs:
      test:
        image: {image}
        inputs: ['src/**']
        modules:
          - node: {{ install: false, cache: false, package_manager: npm{params} }}
        steps:
          - run: node --test
"
    )
}

/// A project whose Node version comes from `files` (`.nvmrc`, or `package.json`'s engines).
fn project(provider: &str, params: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(provider, params))
        .write("package.json", "{ \"name\": \"demo\" }\n")
        .write("src/index.js", "v1");
    for (path, contents) in files {
        repo.write(path, contents);
    }
    repo.commit("c1");
    repo
}

/// One release in `index.json`, newest first as nodejs.org lists them.
struct Release(&'static str, &'static str, Option<&'static str>);

fn publish(dist: &Path, releases: &[Release]) {
    let entries: Vec<serde_json::Value> = releases
        .iter()
        .map(|Release(version, date, lts)| {
            serde_json::json!({
                "version": version,
                "date": date,
                "files": ["linux-x64"],
                "lts": lts.map_or(serde_json::json!(false), |name| serde_json::json!(name)),
            })
        })
        .collect();
    std::fs::write(
        dist.join("index.json"),
        serde_json::to_string(&entries).unwrap(),
    )
    .unwrap();
}

const V20: Release = Release("v20.18.0", "2024-10-03", Some("Iron"));
const V22_11: Release = Release("v22.11.0", "2024-10-29", Some("Jod"));
const V22_12: Release = Release("v22.12.0", "2024-12-02", Some("Jod"));
const V23: Release = Release("v23.3.0", "2024-11-20", None);

fn hash(repo: &Path, dist: &Path) -> (String, String) {
    let output = support::cigen()
        .args(["hash", "--job", "test"])
        .current_dir(repo)
        .env("CIGEN_NODE_DIST_URL", format!("file://{}", dist.display()))
        .output()
        .expect("run cigen hash");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    (
        String::from_utf8_lossy(&output.stdout).trim().to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

/// Whether publishing `after` (having hashed with `before`) changes the job's hash.
fn reruns(repo: &FixtureRepo, before: &[Release], after: &[Release]) -> bool {
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), before);
    let (first, _) = hash(repo.path(), dist.path());
    assert_eq!(
        hash(repo.path(), dist.path()).0,
        first,
        "same index, same hash"
    );
    publish(dist.path(), after);
    hash(repo.path(), dist.path()).0 != first
}

#[test]
fn a_new_release_within_a_loose_version_changes_the_hash() {
    let repo = project("github", "", &[(".nvmrc", "22\n")]);
    assert!(reruns(&repo, &[V22_11, V20], &[V22_12, V22_11, V20]));
    // A release the version doesn't take in leaves the hash alone.
    assert!(!reruns(&repo, &[V22_11, V20], &[V23, V22_11, V20]));
}

#[test]
fn an_exact_version_never_resolves() {
    let repo = project("github", "", &[(".nvmrc", "22.11.0\n")]);
    assert!(!reruns(&repo, &[V22_11], &[V22_12, V22_11]));
}

#[test]
fn lts_follows_the_newest_lts_release() {
    let repo = project("github", "", &[(".nvmrc", "lts/*\n")]);
    assert!(reruns(&repo, &[V22_11, V20], &[V22_12, V22_11, V20]));
    assert!(!reruns(&repo, &[V22_11, V20], &[V23, V22_11, V20]));
    let repo = project("github", "", &[(".nvmrc", "lts/iron\n")]);
    assert!(!reruns(&repo, &[V22_11, V20], &[V22_12, V22_11, V20]));
}

#[test]
fn an_engines_range_follows_the_newest_release_it_allows() {
    let package = "{ \"name\": \"demo\", \"engines\": { \"node\": \">=20 <23\" } }\n";
    let repo = project("github", "", &[("package.json", package)]);
    assert!(reruns(&repo, &[V22_11, V20], &[V22_12, V22_11, V20]));
    assert!(!reruns(&repo, &[V22_11, V20], &[V23, V22_11, V20]));
}

#[test]
fn a_given_version_resolves_too() {
    let repo = project("github", ", version: '22'", &[]);
    assert!(reruns(&repo, &[V22_11], &[V22_12, V22_11]));
}

#[test]
fn an_unreachable_index_runs_the_job_with_a_warning() {
    let repo = project("github", "", &[(".nvmrc", "22\n")]);
    let missing = tempfile::tempdir().unwrap();
    let (first, warning) = hash(repo.path(), missing.path());
    assert!(warning.contains("warning:"), "{warning}");
    assert!(warning.contains("Node `22`"), "{warning}");
    assert_ne!(
        hash(repo.path(), missing.path()).0,
        first,
        "an unresolved version is hashed once, so no pass matches it"
    );
}

/// On CircleCI the job's image, whose tag names an exact version, decides which Node runs, and
/// the image is in the hash already.
#[test]
fn circleci_takes_node_from_the_image_and_never_resolves() {
    let repo = project("circleci", "", &[(".nvmrc", "22\n")]);
    assert!(!reruns(&repo, &[V22_11], &[V22_12, V22_11]));
}

const DAY: i64 = 86_400;
const START: i64 = 1_732_924_800; // 2024-11-30

/// c1 on 30 November 2024, then README-only commits on 1 and 4 December, within the passes'
/// seven days; Node 22.12.0 came out on 2 December.
fn history() -> (FixtureRepo, tempfile::TempDir) {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config("github", ""))
        .write("package.json", "{ \"name\": \"demo\" }\n")
        .write(".nvmrc", "22\n")
        .write("src/index.js", "v1")
        .write("README.md", "v1");
    repo.commit_at("c1", START);
    repo.write("README.md", "v2");
    repo.commit_at("c2", START + DAY);
    repo.write("README.md", "v3");
    repo.commit_at("c3: after Node 22.12.0", START + 4 * DAY);
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), &[V22_12, V23, V22_11, V20]);
    (repo, dist)
}

#[test]
fn replay_reruns_a_job_after_a_release_by_commit_date() {
    let (repo, dist) = history();
    let env = format!("file://{}", dist.path().display());
    let report = support::replay::report(
        repo.path(),
        &["--last", "3"],
        &[("CIGEN_NODE_DIST_URL", env.as_str())],
    );
    assert_eq!(support::replay::counts(&report, "test"), (2, 1));
    assert_eq!(report["model"]["floating_channels"][0], "node 22");

    let fixed = support::replay::report(
        repo.path(),
        &["--last", "3", "--no-resolve"],
        &[("CIGEN_NODE_DIST_URL", env.as_str())],
    );
    assert_eq!(support::replay::counts(&fixed, "test"), (1, 2));
}

#[test]
fn replay_without_the_release_index_fails_with_the_fix() {
    let (repo, _dist) = history();
    let missing = tempfile::tempdir().unwrap();
    let env = format!("file://{}", missing.path().display());
    let output = support::replay::run(
        repo.path(),
        &["--last", "3"],
        &[("CIGEN_NODE_DIST_URL", env.as_str())],
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Node's release index"), "{stderr}");
    assert!(stderr.contains("--no-resolve"), "{stderr}");
}

/// A version no release satisfies can't be installed, so the job runs and says why.
#[test]
fn a_version_with_no_release_runs_the_job_with_a_warning() {
    let repo = project("github", "", &[(".nvmrc", "24\n")]);
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), &[V22_11, V20]);
    let (first, warning) = hash(repo.path(), dist.path());
    assert!(warning.contains("warning:"), "{warning}");
    assert!(
        warning.contains("no Node release satisfies it"),
        "{warning}"
    );
    assert_ne!(hash(repo.path(), dist.path()).0, first);
}
