//! #368: a project may keep `.nvmrc` (nvm) and `.node-version` (fnm, volta) side by side. When
//! they name the same Node, the node module accepts both and hashes both, so a change to either
//! reruns the job; when they disagree, it fails, saying which file to change.

mod support;

use support::fixture_repo::FixtureRepo;

fn repo(nvmrc: &str, node_version: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "modules:\n  - node\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      \
             command: npm test\n",
        )
        .write(".nvmrc", nvmrc)
        .write(".node-version", node_version)
        .write(
            "package.json",
            "{\"packageManager\": \"npm@10.9.0\", \"scripts\": {\"test\": \"echo ok\"}}\n",
        )
        .write("package-lock.json", "{}\n")
        .write("src/index.js", "export const one = 1;\n");
    repo.commit("initial");
    repo
}

fn hash(repo: &FixtureRepo) -> std::process::Output {
    support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap()
}

fn hashed(repo: &FixtureRepo) -> String {
    let output = hash(repo);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn files_that_agree_are_accepted_and_a_change_to_either_reruns_the_job() {
    let repo = repo("22\n", "22\n");
    let before = hashed(&repo);
    repo.write(".node-version", "v22\n");
    let after_node_version = hashed(&repo);
    assert_ne!(before, after_node_version, "a change to .node-version");
    repo.write(".nvmrc", "v22\n");
    assert_ne!(after_node_version, hashed(&repo), "a change to .nvmrc");
}

#[test]
fn files_that_disagree_fail_naming_the_file_to_change() {
    let repo = repo("22\n", "20\n");
    let output = hash(&repo);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains("so change `.node-version` to `22` (or delete it)"),
        "{stderr}"
    );
}
