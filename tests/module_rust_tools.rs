//! The `rust` module's `tools:` (#804): each tool's release is in the job's hash, so a new
//! release of a tool with no exact version reruns the job, and so does a changed pin. The
//! release the hash covers is the one the hash step hands the install step. Through
//! `cigen hash`, with install-action's manifests and the crates.io index in local folders.

mod support;

use cigen::hashing::floating::cargo_tool_output;
use std::path::Path;
use support::fixture_repo::FixtureRepo;

/// A crate whose `test` job runs the rust module with `tools`, generated and committed.
fn repo(tools: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
        )
        .write("Cargo.lock", "version = 4\n")
        .write("src/lib.rs", "\n");
    set_tools(&repo, tools);
    repo
}

fn set_tools(repo: &FixtureRepo, tools: &str) {
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &format!(
            "image: ubuntu-latest\nmodules:\n  - rust: {{ toolchain: 1.85.0, tools: {tools} }}\ninputs: \"src/**\"\nsteps:\n  - run: cargo hack check\n"
        ),
    );
    repo.generate();
    repo.commit("tools");
}

/// Where install-action's manifests and the crates.io index are, for one hash.
struct Lists {
    manifests: tempfile::TempDir,
    index: tempfile::TempDir,
}

impl Lists {
    fn new() -> Self {
        Self {
            manifests: tempfile::tempdir().unwrap(),
            index: tempfile::tempdir().unwrap(),
        }
    }

    /// install-action's manifest of `tool`, listing `versions` and the line keys it holds.
    fn manifest(&self, tool: &str, versions: &[&str]) -> &Self {
        let mut manifest = serde_json::json!({ "rust_crate": tool, "template": null });
        manifest["latest"] = serde_json::json!({ "version": versions[0] });
        for version in versions {
            let line = version.rsplit_once('.').unwrap().0;
            manifest[line] = serde_json::json!({ "version": version });
            manifest[*version] =
                serde_json::json!({ "x86_64_linux_musl": { "url": "u", "hash": "h" } });
        }
        std::fs::write(
            self.manifests.path().join(format!("{tool}.json")),
            manifest.to_string(),
        )
        .unwrap();
        self
    }

    /// The crates.io index file of `name`, with `(version, yanked)` entries.
    fn crate_versions(&self, name: &str, versions: &[(&str, bool)]) -> &Self {
        let path = self
            .index
            .path()
            .join(&name[..2])
            .join(&name[2..4])
            .join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let lines: Vec<String> = versions
            .iter()
            .map(|(version, yanked)| {
                serde_json::json!({ "name": name, "vers": version, "yanked": yanked }).to_string()
            })
            .collect();
        std::fs::write(path, lines.join("\n") + "\n").unwrap();
        self
    }

    /// `cigen hash --job test`: the hash, the hash step's outputs and stderr.
    fn hash(&self, repo: &FixtureRepo) -> (String, String, String) {
        self.hash_planned(repo, "")
    }

    /// `hash`, with the releases a plan handed the job (`--node-releases`).
    fn hash_planned(&self, repo: &FixtureRepo, planned: &str) -> (String, String, String) {
        let outputs = tempfile::NamedTempFile::new().unwrap();
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["hash", "--job", "test", "--output", "hash"])
            .args(["--node-releases", planned])
            .env("GITHUB_OUTPUT", outputs.path())
            .env("CIGEN_CARGO_TOOL_MANIFESTS_URL", url(self.manifests.path()))
            .env("CIGEN_CRATES_INDEX_URL", url(self.index.path()))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        (
            String::from_utf8(output.stdout).unwrap(),
            std::fs::read_to_string(outputs.path()).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    }
}

fn url(dir: &Path) -> String {
    format!("file://{}", dir.display())
}

/// The hash step's output line for `tool`'s release.
fn release_line(tool: &str, release: &str) -> String {
    format!("{}={release}", cargo_tool_output(".", tool))
}

#[test]
fn a_new_release_of_a_tool_with_no_version_reruns_the_job() {
    let repo = repo("[cargo-hack]");
    let lists = Lists::new();
    lists.manifest("cargo-hack", &["0.6.47", "0.6.46"]);
    let (before, outputs, stderr) = lists.hash(&repo);
    assert!(
        outputs.contains(&release_line("cargo-hack", "0.6.47")),
        "{outputs}"
    );
    assert!(!stderr.contains("warning"), "{stderr}");
    assert_eq!(before, lists.hash(&repo).0, "the hash must be stable");
    // A prerelease isn't installed, so it doesn't move the hash.
    lists.manifest("cargo-hack", &["0.7.0-rc.1", "0.6.47", "0.6.46"]);
    assert_eq!(before, lists.hash(&repo).0);
    lists.manifest("cargo-hack", &["0.6.48", "0.6.47"]);
    let (after, outputs, _) = lists.hash(&repo);
    assert_ne!(before, after, "a new release must rerun the job");
    assert!(
        outputs.contains(&release_line("cargo-hack", "0.6.48")),
        "{outputs}"
    );
}

#[test]
fn a_line_floats_only_on_its_own_releases() {
    let repo = repo("[cargo-deny@0.18]");
    let lists = Lists::new();
    lists.manifest("cargo-deny", &["0.18.3", "0.17.9"]);
    let (before, outputs, _) = lists.hash(&repo);
    assert!(
        outputs.contains(&release_line("cargo-deny@0.18", "0.18.3")),
        "{outputs}"
    );
    lists.manifest("cargo-deny", &["0.19.0", "0.18.3"]);
    assert_eq!(before, lists.hash(&repo).0, "0.19.0 isn't in 0.18");
    lists.manifest("cargo-deny", &["0.19.0", "0.18.4", "0.18.3"]);
    assert_ne!(before, lists.hash(&repo).0, "0.18.4 must rerun the job");
}

#[test]
fn a_changed_pin_reruns_the_job() {
    let repo = repo("[cargo-nextest@0.9.100]");
    // An exact release needs no list: it resolves to itself.
    let lists = Lists::new();
    let (before, outputs, stderr) = lists.hash(&repo);
    assert!(!stderr.contains("warning"), "{stderr}");
    assert!(
        outputs.contains(&release_line("cargo-nextest@0.9.100", "0.9.100")),
        "{outputs}"
    );
    assert_eq!(before, lists.hash(&repo).0);
    // A new release doesn't move an exact pin: the job installs the release it names.
    lists.manifest("cargo-nextest", &["0.9.101", "0.9.100"]);
    let (held, outputs, _) = lists.hash(&repo);
    assert_eq!(before, held, "an exact pin must hold its hash");
    assert!(
        outputs.contains(&release_line("cargo-nextest@0.9.100", "0.9.100")),
        "{outputs}"
    );
    set_tools(&repo, "[cargo-nextest@0.9.101]");
    assert_ne!(
        before,
        lists.hash(&repo).0,
        "a changed pin must rerun the job"
    );
}

#[test]
fn a_tool_install_action_has_no_manifest_of_resolves_from_crates_io() {
    let repo = repo("[cargo-sweep]");
    let lists = Lists::new();
    lists.crate_versions("cargo-sweep", &[("0.7.0", false), ("0.8.0-beta.1", false)]);
    let (before, outputs, stderr) = lists.hash(&repo);
    assert!(
        outputs.contains(&release_line("cargo-sweep", "0.7.0")),
        "{outputs}"
    );
    assert!(!stderr.contains("warning"), "{stderr}");
    // A yanked release isn't installed.
    lists.crate_versions("cargo-sweep", &[("0.7.0", false), ("0.7.1", true)]);
    assert_eq!(before, lists.hash(&repo).0);
    lists.crate_versions("cargo-sweep", &[("0.7.0", false), ("0.7.1", false)]);
    assert_ne!(
        before,
        lists.hash(&repo).0,
        "a new release must rerun the job"
    );
}

#[test]
fn a_tool_cigen_cant_resolve_makes_the_job_run() {
    let repo = repo("[cargo-nowhere]");
    let lists = Lists::new();
    let (first, outputs, stderr) = lists.hash(&repo);
    assert!(stderr.contains("cargo-nowhere"), "{stderr}");
    assert!(
        stderr.contains("crates.io has no crate of that name"),
        "{stderr}"
    );
    // No release reaches the install step: it gets the tool as written.
    assert!(
        !outputs.contains(&cargo_tool_output(".", "cargo-nowhere")),
        "{outputs}"
    );
    // Its hash is used once, so no pass matches it.
    assert_ne!(first, lists.hash(&repo).0);
}

#[test]
fn the_install_step_reads_the_release_the_hash_step_wrote() {
    let repo = repo("[cargo-hack, cargo-deny@0.18.3]");
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    // The skip flow's hash step hands its outputs on as one JSON object.
    let output = format!(
        "fromJSON(steps.cigen.outputs.hash-outputs).{}",
        cargo_tool_output(".", "cargo-hack")
    );
    assert!(
        workflow.contains(&format!(
            "tool: ${{{{ {output} && format('cargo-hack@{{0}}', {output}) || 'cargo-hack' }}}},cargo-deny@0.18.3"
        )),
        "{workflow}"
    );
    assert!(
        workflow.contains(cigen::actions::INSTALL_ACTION),
        "{workflow}"
    );
}

/// A plan hands the job the release it hashed (`cargo_tool:<tool>` in `node_releases_<job>`), and
/// the job hashes that release as given, though a newer one is out by the time it runs: its hash
/// is the plan's, so the plan finds its pass.
#[test]
fn a_planned_job_hashes_the_tools_release_its_plan_hashed() {
    let repo = repo("[cargo-hack]");
    let lists = Lists::new();
    lists.manifest("cargo-hack", &["0.6.47", "0.6.46"]);
    let (planned, _, _) = lists.hash(&repo);
    lists.manifest("cargo-hack", &["0.6.48", "0.6.47"]);
    let (own, outputs, stderr) = lists.hash_planned(&repo, r#"{"cargo_tool:cargo-hack":"0.6.47"}"#);
    assert_eq!(
        own, planned,
        "the job must hash the release its plan hashed"
    );
    assert!(
        outputs.contains(&release_line("cargo-hack", "0.6.47")),
        "{outputs}"
    );
    assert!(!stderr.contains("warning"), "{stderr}");
}
