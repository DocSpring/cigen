//! A submodule an input reaches other than by a glob: through a link, through a path a step
//! names (a script, a local action), or through a module's files. Each counts the submodule's
//! pin, whether it's checked out or not.

use crate::support;

use support::fixture_repo::FixtureRepo;
use support::submodule::{
    config_running, hash, same_checked_out_or_not_and_changes_with_the_pin, with_submodule_config,
};
#[cfg(unix)]
use support::submodule::{pin_a_new_commit, with_submodule};

/// Unix only: a Windows checkout needs symlink rights to make the link.
#[cfg(unix)]
#[test]
fn a_link_to_a_directory_holding_a_submodule_counts_its_pin() {
    for target in ["e2e", "e2e/assets"] {
        let (repo, sub) = with_submodule("/link");
        std::os::unix::fs::symlink(target, repo.path().join("link")).unwrap();
        repo.commit("link");
        let before = hash(repo.path());
        pin_a_new_commit(&repo, &sub);
        assert_ne!(hash(repo.path()), before, "{target}");
    }
}

/// Unix only, as above. A link to a path inside a submodule hashes by the submodule's pin,
/// whether it's checked out (CI) or not (replay), and the same either way.
#[cfg(unix)]
#[test]
fn a_link_into_a_submodule_counts_its_pin() {
    // Each case: the links to make, as (link, target), and the last is the input. The last case
    // is a chain: `l2` goes through `l1`, whose target is missing when deinitialised.
    let cases: [&[(&str, &str)]; 3] = [
        &[("inlink", "e2e/assets/src")],
        &[("inlink", "e2e/assets/src/a.c")],
        &[("l1", "e2e/assets/src"), ("l2", "l1/a.c")],
    ];
    for links in cases {
        let input = format!("/{}", links.last().unwrap().0);
        let (repo, sub) = with_submodule(&input);
        for (link, target) in links {
            std::os::unix::fs::symlink(target, repo.path().join(link)).unwrap();
        }
        repo.commit("link");
        same_checked_out_or_not_and_changes_with_the_pin(&repo, &sub, &format!("{links:?}"));
    }
}

/// A file a step names inside a submodule counts by its pin, checked out or not.
#[test]
fn a_file_a_step_names_inside_a_submodule_counts_its_pin() {
    let (repo, sub) = with_submodule_config(&config_running("/e2e/t.ts", "sh e2e/assets/a.txt"));
    same_checked_out_or_not_and_changes_with_the_pin(&repo, &sub, "a step names e2e/assets/a.txt");
}

/// A module's lockfile inside a submodule (`node: { path: web }`, with `web` a submodule)
/// counts its pin: the pattern's literal leading segments reach inside it.
#[test]
fn a_module_lockfile_inside_a_submodule_counts_its_pin() {
    let (repo, sub) = web_submodule();
    let before = hash(repo.path());

    sub.write("pnpm-lock.yaml", "lockfileVersion: '9.0'\n# bumped\n");
    sub.commit("bump");
    repo.git_output(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "update",
        "--quiet",
        "--remote",
        "web",
    ]);
    repo.commit("pin the bump");
    assert_ne!(hash(repo.path()), before);
}

/// A module whose path is in a submodule reads files there (`web/package.json`), so the
/// submodule must be checked out before the hash step: deinitialised, hashing fails, saying so.
#[test]
fn a_module_in_a_submodule_that_isnt_checked_out_fails_to_hash() {
    let (repo, _sub) = web_submodule();
    repo.git_output(&["submodule", "deinit", "--quiet", "--force", "web"]);
    let output = support::cigen()
        .args(["hash", "--job", "e2e"])
        .current_dir(repo.path())
        .output()
        .expect("run cigen hash");
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("inside the submodule `web`, which isn't checked out")
            && stderr.contains("check submodules out before the hash step"),
        "{stderr}"
    );
}

/// A repository whose job uses `node: { path: web }`, with `web` a submodule holding a pnpm
/// project, and the submodule's own repository.
fn web_submodule() -> (FixtureRepo, FixtureRepo) {
    let sub = FixtureRepo::new();
    sub.write("package.json", "{\"packageManager\": \"pnpm@9.15.0\"}\n")
        .write("pnpm-lock.yaml", "lockfileVersion: '9.0'\n");
    sub.commit("a");
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      e2e:\n        image: ubuntu-latest\n        \
         inputs: [\"/e2e/t.ts\"]\n        modules:\n          - node: { path: web }\n        \
         steps:\n          - run: make e2e\n",
    )
    .write(".nvmrc", "22\n")
    .write("e2e/t.ts", "t");
    let url = sub.path().to_string_lossy().into_owned();
    repo.git_output(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "--quiet",
        &url,
        "web",
    ]);
    repo.commit("init");
    (repo, sub)
}

/// A local action in a submodule (`uses: ./e2e/assets`) counts its pin, checked out or not.
#[test]
fn a_local_action_in_a_submodule_counts_its_pin() {
    let config = "provider: github\nworkflows:\n  ci:\n    jobs:\n      e2e:\n        image: ubuntu-latest\n        \
                  inputs: [\"/e2e/t.ts\"]\n        steps:\n          - uses: ./e2e/assets\n";
    let (repo, sub) = with_submodule_config(config);
    same_checked_out_or_not_and_changes_with_the_pin(&repo, &sub, "uses: ./e2e/assets");
}

/// Unix only, as above. A link whose path goes through a submodule and out again
/// (`e2e/assets/src/../../t.ts`) resolves to `e2e/t.ts` whether the submodule is checked out or
/// not, and counts the submodule's pin too.
#[cfg(unix)]
#[test]
fn a_link_through_a_submodule_and_out_counts_its_target_and_the_pin() {
    let (repo, sub) = with_submodule("/l1");
    std::os::unix::fs::symlink("e2e/assets/src/../../t.ts", repo.path().join("l1")).unwrap();
    repo.commit("link");
    same_checked_out_or_not_and_changes_with_the_pin(&repo, &sub, "through and out");
    // Deinitialised, editing the target still reruns the job.
    let before = hash(repo.path());
    repo.write("e2e/t.ts", "t2");
    assert_ne!(hash(repo.path()), before);
}
