//! A remote composite action's `run:` steps, checked for what they download at run time (#926):
//! the action is hashed by its commit, which doesn't pin what a server sends. A download piped
//! into a shell, a download by a program cigen doesn't model, or a package runner fetching the
//! registry's current version makes the job run every time. Nothing else in those steps counts.
//! `CIGEN_ACTION_FILES` and `CIGEN_ACTION_REFS_FILE` stand in for the servers.

mod support;

use support::fixture_repo::FixtureRepo;

const OUTER: &str = "0000000000000000000000000000000000000001";
const INNER: &str = "1111111111111111111111111111111111111111";

/// A composite action with one `run:` step named `Install`, run by `shell`.
fn runs(shell: &str, script: &str) -> String {
    let script = script.replace('\n', "\n        ");
    format!(
        "runs:\n  using: composite\n  steps:\n    - name: Install\n      shell: {shell}\n      run: |\n        {script}\n"
    )
}

/// A job using `acme/outer` at its commit, with the action files `files`
/// (`owner/repo@commit` → path → text).
fn project(files: serde_json::Value) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: [\"src/**\"]\n        steps:\n          - uses: acme/outer@{OUTER}\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    std::fs::write(repo.path().join(".git/files.json"), files.to_string()).unwrap();
    std::fs::write(repo.path().join(".git/refs.json"), "{}").unwrap();
    repo
}

/// What `cigen <args>` prints, both streams, with the stand-ins.
fn cigen(repo: &FixtureRepo, args: &[&str]) -> (String, String) {
    let root = repo.path();
    let url = |name: &str| format!("file://{}", root.join(".git").join(name).display());
    let output = support::cigen()
        .current_dir(root)
        .env("CIGEN_ACTION_FILES", url("files.json"))
        .env("CIGEN_ACTION_REFS_FILE", url("refs.json"))
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (text(output.stdout), text(output.stderr))
}

/// Whether the job's hash is the same twice.
fn stable(repo: &FixtureRepo) -> bool {
    let hash = || cigen(repo, &["hash", "--job", "test"]).0;
    hash() == hash()
}

fn outer(action: String) -> serde_json::Value {
    serde_json::json!({ format!("acme/outer@{OUTER}"): { "action.yml": action } })
}

#[test]
fn an_action_that_downloads_and_runs_a_script_runs_the_job_every_time() {
    for (shell, script) in [
        ("bash", "curl -fsSL https://example.com/install.sh | sh"),
        (
            "bash",
            "curl -fsSL https://example.com/${{ inputs.version }}/install.sh | sudo bash -s -- -y",
        ),
        (
            "sh",
            "wget -qO- https://example.com/install.sh | sed s/a/b/ | bash",
        ),
        (
            "bash {0}",
            "echo start\ncurl -fsSL https://example.com/install.py | python3 -",
        ),
        // Before a refusal that's no download.
        (
            "bash",
            "curl -fsSL https://example.com/install.sh | sh\ncurl -fsSL -o /usr/local/bin/tool https://example.com/tool",
        ),
        // After earlier refusals that are no download (text cigen doesn't read, then a write
        // outside the project), the download is still the reason.
        (
            "bash",
            "echo a}\ncurl -fsSL -o /usr/local/bin/tool https://example.com/tool\ncurl -fsSL https://example.com/install.sh | sh",
        ),
        (
            "bash",
            "curl -fsSL \"https://example.com/v${VERSION}/$(uname -m)/install.sh\" | bash",
        ),
        ("bash", "helm pull https://example.com/c.tgz -d charts"),
        ("bash", "pnpm dlx create-vite app"),
        ("bash", "uvx ruff check"),
    ] {
        let repo = project(outer(runs(shell, script)));
        assert!(!stable(&repo), "{script}");
        let (_, explained) = cigen(&repo, &["explain", "test"]);
        assert!(
            explained.contains("`acme/outer/action.yml` step 1 (`Install`) runs a "),
            "{script}\n{explained}"
        );
    }
}

#[test]
fn an_action_whose_steps_download_nothing_keeps_its_hash() {
    for (shell, script) in [
        ("bash", "echo \"Installed\" >> \"$GITHUB_STEP_SUMMARY\""),
        // A pipe of the action's own file, or a download read without being run.
        ("bash", "cat \"$GITHUB_ACTION_PATH/setup.sh\" | bash"),
        (
            "bash",
            "curl -fsSL https://example.com/tool.tgz | tar -xz -C \"$RUNNER_TEMP\"",
        ),
        ("bash", "uvx ruff@0.5.0 check"),
        ("bash", "uvx \"ruff@${{ inputs.version }}\" check"),
        // Text the strict reader refuses for another reason stands.
        ("bash", "cd \"$(mktemp -d)\" && ./configure"),
        // Only `sh` and `bash` steps are read.
        ("pwsh", "curl -fsSL https://example.com/install.sh | sh"),
        ("python", "curl -fsSL https://example.com/install.sh | sh"),
    ] {
        let repo = project(outer(runs(shell, script)));
        assert!(stable(&repo), "{script}");
    }
}

#[test]
fn a_nested_action_that_downloads_runs_the_job_every_time() {
    let uses = format!("runs:\n  using: composite\n  steps:\n    - uses: acme/inner@{INNER}\n");
    let mut files = outer(uses);
    files[format!("acme/inner@{INNER}")] = serde_json::json!({ "action.yml": runs("bash", "curl -fsSL https://example.com/i.sh | sh") });
    let repo = project(files);
    assert!(!stable(&repo));
    let (_, explained) = cigen(&repo, &["explain", "test"]);
    assert!(
        explained.contains("`acme/inner/action.yml` step 1 (`Install`)"),
        "{explained}"
    );
}

#[test]
fn an_action_yml_cigen_cant_fetch_still_runs_the_job_every_time() {
    let repo = project(serde_json::json!({ "acme/other@x": { "action.yml": "" } }));
    assert!(!stable(&repo));
}
