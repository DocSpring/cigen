//! A module whose package manager finds no lockfile picks its dependencies' versions when the job
//! runs, and no hash covers them (#342). `validate` says so once per lockfile, naming the jobs,
//! and `explain` beside the lockfile's input line. Only a note: the hash is unchanged.

mod support;

use serde_json::Value;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        modules: [{ rust: { toolchain: '1.85.0' } }]
        inputs: ['src/**']
        steps: [{ run: cargo test }]
      lint:
        image: ubuntu-latest
        modules: [{ rust: { toolchain: '1.85.0' } }]
        inputs: ['src/**']
        steps: [{ run: cargo clippy }]
      member:
        image: ubuntu-latest
        modules: [{ rust: { toolchain: '1.85.0', path: ws/member } }]
        inputs: ['src/**']
        steps: [{ run: cargo test }]
      web:
        image: ubuntu-latest
        modules: [{ node: { version: '22.12.0', path: web, install: false, cache: false, package_manager: npm } }]
        inputs: ['src/**']
        steps: [{ run: npm test }]
      site:
        image: ubuntu-latest
        modules: [{ node: { version: '22.12.0', path: site, install: false, cache: false, package_manager: npm } }]
        inputs: ['src/**']
        steps: [{ run: npm test }]
      gems:
        image: ubuntu-latest
        modules: [{ ruby: { install: false, cache: false } }]
        inputs: ['src/**']
        steps: [{ run: bundle exec rake }]
";

/// No `Cargo.lock`, `Gemfile.lock` or `web/package-lock.json`. `ws/member`'s lockfile is at its
/// workspace root, and `site` has its own.
fn repo() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG)
        .write("src/lib.rs", "pub fn f() {}\n")
        .write("Cargo.toml", "[package]\nname = \"demo\"\n")
        .write("ws/Cargo.toml", "[workspace]\nmembers = [\"member\"]\n")
        .write("ws/Cargo.lock", "# lock\n")
        .write("ws/member/Cargo.toml", "[package]\nname = \"member\"\n")
        .write("web/package.json", "{}\n")
        .write("site/package.json", "{}\n")
        .write("site/package-lock.json", "{}\n")
        .write("Gemfile", "source 'https://rubygems.org'\n")
        .write(".ruby-version", "3.3.6\n");
    repo.commit("initial");
    repo
}

fn cigen(repo: &FixtureRepo, args: &[&str]) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

const AFTER: &str = "picks the dependencies' versions when the job runs, and no hash covers \
                     them, so a job that passed can skip after a dependency's new release. \
                     Commit the lockfile, or rely on a scheduled run (`triggers: schedules`), \
                     which runs every job";

#[test]
fn validate_notes_each_missing_lockfile_once() {
    let repo = repo();
    let report: Value = serde_json::from_str(&cigen(&repo, &["validate", "--format", "json"]))
        .expect("validate prints JSON");
    assert_eq!(report["valid"], true, "{report:#}");
    let notes: Vec<&str> = report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|warning| warning["code"] == "lockfile_missing")
        .map(|warning| warning["message"].as_str().unwrap())
        .collect();
    assert_eq!(
        notes,
        [
            format!("no `Cargo.lock` at the project root (jobs `lint` and `test`): cargo {AFTER}"),
            format!("no `Gemfile.lock` at the project root (job `gems`): Bundler {AFTER}"),
            format!(
                "no `package-lock.json` in `web` or a folder above it (job `web`): npm {AFTER}"
            ),
        ]
    );
}

#[test]
fn explain_gives_the_note_beside_the_lockfile() {
    let repo = repo();
    let text = cigen(&repo, &["explain", "test"]);
    let line = text
        .lines()
        .position(|line| line.starts_with("  /Cargo.lock (") && line.ends_with("no files)"))
        .unwrap_or_else(|| panic!("{text}"));
    assert_eq!(
        text.lines().nth(line + 1),
        Some(format!("    note: no `Cargo.lock` at the project root: cargo {AFTER}").as_str()),
        "{text}"
    );
    let json: Value = serde_json::from_str(&cigen(&repo, &["explain", "web", "--format", "json"]))
        .expect("explain prints JSON");
    assert_eq!(
        json["lockfile_notes"],
        serde_json::json!([format!(
            "no `package-lock.json` in `web` or a folder above it: npm {AFTER}"
        )])
    );
    for job in ["member", "site"] {
        let text = cigen(&repo, &["explain", job]);
        assert!(!text.contains("note:"), "{job}: {text}");
        let json: Value =
            serde_json::from_str(&cigen(&repo, &["explain", job, "--format", "json"])).unwrap();
        assert!(json.get("lockfile_notes").is_none(), "{job}: {json:#}");
    }
}

/// The note changes no hash: hashing never looks for the lockfile, which only the note does, and
/// `explain` gives the hash `cigen hash` does. A literal hash from before the note would change
/// with every release (the version is hashed), so this checks the code path instead.
#[test]
fn the_note_changes_no_hash() {
    use cigen::modules::lockfile_note::checks;
    let repo = repo();
    let config = cigen::config::load_for_hashing(&repo.path().join("cigen.yml"), repo.path())
        .expect("the config loads");
    let jobs = ["test", "web", "gems"];
    let before = checks();
    let mut files = cigen::hashing::FileHasher::new(None);
    let hashes: Vec<String> = jobs
        .iter()
        .map(|job| {
            cigen::hashing::hash_job(
                &config,
                job,
                repo.path(),
                &mut files,
                None,
                None,
                None,
                &cigen::hashing::PipelineValues::default(),
            )
            .unwrap()
            .hash
        })
        .collect();
    assert_eq!(checks(), before, "hashing looked for a lockfile");
    for job in jobs {
        let missing = cigen::modules::missing_lockfiles(&config, job, repo.path()).unwrap();
        assert_eq!(missing.len(), 1, "{job}: {missing:?}");
    }
    assert!(checks() > before, "the note's check isn't counted");
    for (job, hash) in jobs.iter().zip(&hashes) {
        let explained: Value =
            serde_json::from_str(&cigen(&repo, &["explain", job, "--format", "json"])).unwrap();
        assert!(explained.get("lockfile_notes").is_some(), "{job}");
        assert_eq!(explained["hash"], hash.as_str(), "{job}");
        assert_eq!(cigen(&repo, &["hash", "--job", job]).trim(), hash, "{job}");
    }
}

/// A gitignored `Cargo.lock` on a developer's machine isn't in CI's checkout: as hashing lists
/// files, it's missing, so the note still says so.
#[test]
fn an_ignored_lockfile_is_missing() {
    let repo = repo();
    repo.write(".gitignore", "/Cargo.lock\n");
    repo.commit("ignore the lockfile");
    repo.write("Cargo.lock", "# built here\n");
    let text = cigen(&repo, &["explain", "test"]);
    assert!(
        text.contains("    note: no `Cargo.lock` at the project root: "),
        "{text}"
    );
}
