//! A job on a GitHub-hosted Windows runner, which the planner hashes on Linux. cigen hashes a
//! file by its git object ID and the settings that decide its checkout bytes, so the planner
//! hashes the job with the runner's settings (`cigen::hashing::HOSTED_WINDOWS_CHECKOUT`) and gets
//! the hash the job's own CRLF checkout gives. Anything about the runner's checkout the planner
//! didn't assume moves the job's own hash, which it records under, so the plan runs it.

mod support;

use std::collections::BTreeMap;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      t:\n        \
                      image: windows-latest\n        inputs: ['src/**']\n        steps:\n          \
                      - run: echo testing\n";

fn repo() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG)
        .write("src/a.txt", "one\ntwo\n")
        .write("src/b.txt", "three\n");
    repo.commit("initial");
    repo
}

/// CI's environment for the repo's HEAD, so the checkout guard trusts the index.
fn ci(repo: &FixtureRepo) -> Vec<(&'static str, String)> {
    vec![
        ("GITHUB_ACTIONS", "true".to_string()),
        ("GITHUB_SHA", repo.rev("HEAD")),
    ]
}

/// The hash the planner gives job `t`, hashed for hosted Windows or not.
fn planned(repo: &FixtureRepo, windows: bool) -> String {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("output");
    let mut args = vec!["plan", "--github-hashes", "--github-job", "t"];
    if windows {
        args.extend(["--github-windows-job", "t"]);
    }
    support::cigen()
        .current_dir(repo.path())
        .env("GITHUB_OUTPUT", &output)
        .env("RUNNER_OS", "Linux")
        .envs(ci(repo))
        .args(&args)
        .assert()
        .success();
    let outputs: BTreeMap<String, String> = std::fs::read_to_string(&output)
        .unwrap()
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    let hash = outputs["hash_t"].clone();
    assert!(!hash.starts_with("unplanned"), "{hash}");
    hash
}

/// The hash job `t` gives itself in its own run, with the index trusted (`ci`) or read from
/// the disk.
fn own(repo: &FixtureRepo, ci_env: bool) -> String {
    let mut command = support::cigen();
    command
        .current_dir(repo.path())
        .env_remove("GITHUB_OUTPUT")
        .args(["hash", "--job", "t"]);
    if ci_env {
        command.envs(ci(repo));
    }
    let stdout = command.assert().success().get_output().stdout.clone();
    String::from_utf8(stdout).unwrap().trim().to_string()
}

/// Makes the repo's checkout the one a runner with these settings gives: sets them, then
/// checks every file out again.
fn check_out_as(repo: &FixtureRepo, settings: &[(&str, &str)]) {
    for (key, value) in settings {
        repo.git_output(&["config", key, value]);
    }
    for path in ["src/a.txt", "src/b.txt"] {
        std::fs::remove_file(repo.path().join(path)).unwrap();
    }
    repo.git_output(&["checkout", "--", "src"]);
}

fn bytes(repo: &FixtureRepo, path: &str) -> Vec<u8> {
    std::fs::read(repo.path().join(path)).unwrap()
}

/// The runner's checkout has CRLF text, yet the job hashes itself to the plan's hash, whether
/// it reads the index or the disk.
#[test]
fn a_hosted_windows_checkout_hashes_as_the_planner_did() {
    let repo = repo();
    let plan = planned(&repo, true);
    assert_ne!(
        plan,
        planned(&repo, false),
        "the Windows checkout must count"
    );
    check_out_as(&repo, &[("core.autocrlf", "true")]);
    assert_eq!(bytes(&repo, "src/a.txt"), b"one\r\ntwo\r\n");
    assert_eq!(own(&repo, true), plan);
    assert_eq!(own(&repo, false), plan);
}

/// A runner whose settings aren't the ones the planner assumed (an image that changed them, a
/// step that set them) hashes to something else, which the plan never finds: the job runs.
#[test]
fn a_runner_with_other_line_ending_settings_hashes_to_something_else() {
    for settings in [
        &[("core.autocrlf", "input")][..],
        &[("core.autocrlf", "false")][..],
        &[("core.autocrlf", "true"), ("core.eol", "lf")][..],
    ] {
        let repo = repo();
        let plan = planned(&repo, true);
        check_out_as(&repo, settings);
        assert_ne!(own(&repo, true), plan, "{settings:?}");
    }
}

/// Attributes from outside the repository (`.git/info/attributes`, `core.attributesFile`) that
/// the runner has and the planner doesn't move the job's own hash.
#[test]
fn attributes_from_outside_the_repository_move_the_runners_hash() {
    let repo = repo();
    let plan = planned(&repo, true);
    check_out_as(&repo, &[("core.autocrlf", "true")]);
    std::fs::write(repo.path().join(".git/info/attributes"), "*.txt -text\n").unwrap();
    assert_ne!(own(&repo, true), plan);

    let repo = self::repo();
    let plan = planned(&repo, true);
    let file = repo.path().join(".git/elsewhere-attributes");
    std::fs::write(&file, "src/a.txt eol=lf\n").unwrap();
    check_out_as(
        &repo,
        &[
            ("core.autocrlf", "true"),
            ("core.attributesFile", file.to_str().unwrap()),
        ],
    );
    assert_ne!(own(&repo, true), plan);
}

/// An LFS pointer hashes with its filter's config: the runner's, as the planner's, gives the
/// plan's hash, and a filter configured otherwise on the runner gives another.
#[test]
fn an_lfs_pointer_hashes_with_its_filters_config() {
    let pointer = "version https://git-lfs.github.com/spec/v1\n\
                   oid sha256:4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393\n\
                   size 12345\n";
    // `cat` stands in for git-lfs, which the test machine needn't have: `git status` in the
    // checkout check runs the clean filter on a file whose stat data it can't trust.
    let lfs = [
        ("filter.lfs.clean", "cat"),
        ("filter.lfs.smudge", "cat"),
        ("filter.lfs.required", "true"),
    ];
    let with_pointer = || {
        let repo = repo();
        repo.write(
            ".gitattributes",
            "src/*.bin filter=lfs diff=lfs merge=lfs -text\n",
        )
        .write("src/big.bin", pointer);
        repo.commit("an LFS pointer");
        // Set after the commit and the checkout, as the hosted images set it before theirs: the
        // trusted index gives the pointer's blob, and only the config's text is hashed.
        for (key, value) in lfs {
            repo.git_output(&["config", key, value]);
        }
        repo
    };
    let repo = with_pointer();
    let plan = planned(&repo, true);
    repo.git_output(&["config", "core.autocrlf", "true"]);
    assert_eq!(own(&repo, true), plan);

    let repo = with_pointer();
    let plan = planned(&repo, true);
    repo.git_output(&["config", "core.autocrlf", "true"]);
    repo.git_output(&["config", "filter.lfs.smudge", "cat -u"]);
    assert_ne!(own(&repo, true), plan);
}

/// A file committed with CRLF checks out the same bytes on Windows as an LF one does, but its
/// blob differs, and so does the plan's hash: the job runs, as it would have on Linux.
#[test]
fn a_file_flipped_to_crlf_in_its_blob_moves_the_plans_hash() {
    let repo = repo();
    let before = planned(&repo, true);
    repo.write("src/a.txt", "one\r\ntwo\r\n");
    repo.commit("CRLF in the blob");
    assert_ne!(planned(&repo, true), before);
}

/// A `.gitattributes` change that changes what a Windows checkout writes moves the plan's hash,
/// though no file's blob changed.
#[test]
fn a_gitattributes_change_moves_the_plans_hash() {
    for attributes in ["src/a.txt -text\n", "src/a.txt eol=lf\n", "* text=auto\n"] {
        let repo = repo();
        let before = planned(&repo, true);
        repo.write(".gitattributes", attributes);
        repo.commit("attributes");
        assert_ne!(planned(&repo, true), before, "{attributes}");
    }
}

/// A key set the same in two config files (macOS sets `filter.lfs.*` in its system and global
/// config) hashes as one, as git reads it: the job hashes as the planner, which has it once.
#[test]
fn a_config_key_set_twice_hashes_as_once() {
    let repo = repo();
    repo.write(".gitattributes", "src/a.txt filter=fake\n");
    repo.commit("a filter");
    repo.git_output(&["config", "filter.fake.clean", "cat"]);
    let once = own(&repo, true);
    let global = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(global.path(), "[filter \"fake\"]\n\tclean = cat\n").unwrap();
    let mut command = support::cigen();
    command
        .current_dir(repo.path())
        .env_remove("GITHUB_OUTPUT")
        .env("GIT_CONFIG_GLOBAL", global.path())
        .envs(ci(&repo))
        .args(["hash", "--job", "t"]);
    let twice = String::from_utf8(command.assert().success().get_output().stdout.clone())
        .unwrap()
        .trim()
        .to_string();
    assert_eq!(twice, once);
}
