//! Outside a git checkout there's no index to read a submodule's pin from, so when
//! `.gitmodules` lists a submodule every `cigen hash` fails, whichever way an input would reach
//! it: missing the pin would skip a job whatever the pin. Without `.gitmodules` hashing outside
//! git works as usual (`tests/it/glob_inputs.rs`, `tests/it/symlink_inputs.rs`).

use crate::support;

use support::submodule::{
    config, config_running, hash_outside_git, with_submodule, with_submodule_config,
};

fn assert_refused(output: &std::process::Output, case: &str) {
    assert!(!output.status.success(), "{case}: {output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(
            "isn't a git checkout, so cigen can't read the commits its submodules are pinned to"
        ),
        "{case}: {stderr}"
    );
}

#[test]
fn outside_git_a_glob_reaching_a_submodule_fails_to_hash() {
    let (repo, _sub) = with_submodule("e2e/**");
    assert_refused(&hash_outside_git(&repo), "e2e/**");
}

#[test]
fn outside_git_a_file_a_step_names_in_a_submodule_fails_to_hash() {
    let (repo, _sub) = with_submodule_config(&config_running("/e2e/t.ts", "sh e2e/assets/a.txt"));
    assert_refused(&hash_outside_git(&repo), "a step names e2e/assets/a.txt");
}

/// Unix only: a link into the submodule, dangling once it isn't checked out, or to a file there.
#[cfg(unix)]
#[test]
fn outside_git_a_link_into_a_submodule_fails_to_hash() {
    for target in ["e2e/assets/src", "e2e/assets/src/a.c"] {
        let (repo, _sub) = with_submodule("/inlink");
        std::os::unix::fs::symlink(target, repo.path().join("inlink")).unwrap();
        repo.commit("link");
        assert_refused(&hash_outside_git(&repo), target);
    }
}

#[test]
fn outside_git_a_local_action_in_a_submodule_fails_to_hash() {
    let config = config("/e2e/t.ts").replace("- run: make e2e", "- uses: ./e2e/assets");
    assert!(config.contains("uses: ./e2e/assets"), "{config}");
    let (repo, _sub) = with_submodule_config(&config);
    assert_refused(&hash_outside_git(&repo), "uses: ./e2e/assets");
}
