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
    project_with("", files)
}

/// [`project`], the step giving the action `with` (YAML lines, indented as the step's keys).
fn project_with(with: &str, files: serde_json::Value) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: [\"src/**\"]\n        steps:\n          - uses: acme/outer@{OUTER}\n{with}"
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
        // A download written to a file the step then runs (#937 review).
        (
            "bash",
            "curl -fsSL -o install.sh https://example.com/i.sh && sh install.sh",
        ),
        ("sh", "wget -O x.sh https://example.com/x.sh; bash x.sh"),
        (
            "bash",
            "curl -fsSL https://example.com/i.sh > i.sh\nsource ./i.sh",
        ),
        (
            "bash",
            "curl -o tool https://example.com/tool; chmod +x tool; ./tool --version",
        ),
        (
            "bash",
            "curl -fsSLo \"$RUNNER_TEMP/tool\" https://example.com/tool\nchmod +x \"$RUNNER_TEMP/tool\"\n\"$RUNNER_TEMP/tool\" --version",
        ),
        (
            "bash",
            "wget --output-document=setup.py https://example.com/s.py\nsudo python3 setup.py",
        ),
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
        // A downloaded file that isn't run, or another file run.
        (
            "bash",
            "curl -fsSL -o tool.tgz https://example.com/t.tgz; tar -xzf tool.tgz",
        ),
        (
            "bash",
            "curl -fsSL -o a.sh https://example.com/a.sh; sh \"$GITHUB_ACTION_PATH/b.sh\"",
        ),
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

/// `uvx "ruff@${{ inputs.version }}"` in an action whose `version` input is declared by
/// `input` (YAML lines under `version:`), used with `with` (#937 review).
fn version_input(input: &str, with: &str) -> FixtureRepo {
    let action = runs("bash", "uvx \"ruff@${{ inputs.version }}\" check");
    let action = format!("inputs:\n  version:\n    description: ruff's version\n{input}{action}");
    project_with(with, outer(action))
}

#[test]
fn a_version_input_counts_as_pinned_only_when_its_value_names_a_release() {
    let with = |value: &str| format!("            with:\n              version: {value}\n");
    for (input, given) in [
        ("    default: 0.5.0\n", String::new()),
        ("    default: latest\n", with("0.6.0")),
        ("", with("\"0.6.0\"")),
    ] {
        let repo = version_input(input, &given);
        assert!(stable(&repo), "{input}{given}");
    }
    for (input, given) in [
        ("    default: latest\n", String::new()),
        ("    default: \"\"\n", String::new()),
        ("    default: \"*\"\n", String::new()),
        ("    required: true\n", String::new()),
        ("    default: 0.5.0\n", with("stable")),
        ("    default: 0.5.0\n", with("${{ matrix.ruff }}")),
    ] {
        let repo = version_input(input, &given);
        assert!(!stable(&repo), "{input}{given}");
    }
    // An input the action doesn't declare has no value cigen can see.
    let repo = project(outer(runs(
        "bash",
        "uvx \"ruff@${{ inputs.version }}\" check",
    )));
    assert!(!stable(&repo));
}

#[test]
fn a_nested_action_reads_the_version_its_caller_hands_on() {
    let uses = |version: &str| {
        format!(
            "inputs:\n  version:\n    default: {version}\nruns:\n  using: composite\n  steps:\n    - uses: acme/inner@{INNER}\n      with:\n        version: ${{{{ inputs.version }}}}\n"
        )
    };
    let inner = "inputs:\n  version:\n    required: true\n".to_string()
        + &runs("bash", "uvx \"ruff@${{ inputs.version }}\" check");
    for (version, pinned) in [("0.5.0", true), ("latest", false)] {
        let mut files = outer(uses(version));
        files[format!("acme/inner@{INNER}")] = serde_json::json!({ "action.yml": inner });
        assert_eq!(stable(&project(files)), pinned, "{version}");
    }
}
