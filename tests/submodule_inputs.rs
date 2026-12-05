//! A git submodule under a job's input glob. `git ls-files` lists it as one entry, its gitlink,
//! and cigen hashes the commit it's pinned to: changing the pin reruns the job, and nothing
//! inside the submodule counts. It hashes the same checked out or not (CI with `submodules:
//! recursive`, or replay's worktrees, which don't check submodules out), or with its directory
//! gone. An input that reaches inside a submodule (`e2e/assets/**/*.c`, `**/*.c`) counts its pin
//! too, since git lists nothing inside it; so does a link to a directory holding one.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

fn config(input: &str) -> String {
    config_running(input, "make e2e")
}

fn config_running(input: &str, run: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      e2e:\n        image: ubuntu-latest\n        inputs: [\"{input}\"]\n        steps:\n          - run: {run}\n"
    )
}

fn hash(dir: &Path) -> String {
    let output = support::cigen()
        .args(["hash", "--job", "e2e"])
        .current_dir(dir)
        .output()
        .expect("run cigen hash");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// A repository with `e2e/t.ts` and the submodule `e2e/assets` (holding `a.txt` and
/// `src/a.c`), hashing `input`, and the submodule's own repository, to add commits to.
fn with_submodule(input: &str) -> (FixtureRepo, FixtureRepo) {
    with_submodule_config(&config(input))
}

/// [`with_submodule`] with the whole config.
fn with_submodule_config(config: &str) -> (FixtureRepo, FixtureRepo) {
    let sub = FixtureRepo::new();
    sub.write("a.txt", "a").write("src/a.c", "int a;");
    sub.commit("a");
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config).write("e2e/t.ts", "t");
    let url = sub.path().to_string_lossy().into_owned();
    repo.git_output(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "--quiet",
        &url,
        "e2e/assets",
    ]);
    repo.commit("init");
    (repo, sub)
}

/// Commits a change to the submodule and pins it.
fn pin_a_new_commit(repo: &FixtureRepo, sub: &FixtureRepo) {
    sub.write("a.txt", "b").write("src/a.c", "int b;");
    sub.commit("b");
    repo.git_output(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "update",
        "--quiet",
        "--remote",
        "e2e/assets",
    ]);
    repo.commit("pin b");
}

#[test]
fn a_submodule_hashes_by_its_pinned_commit() {
    let (repo, sub) = with_submodule("e2e/**");
    let before = hash(repo.path());

    // A change inside the checked-out submodule that isn't pinned doesn't count.
    std::fs::write(repo.path().join("e2e/assets/a.txt"), "edited").unwrap();
    assert_eq!(hash(repo.path()), before);
    repo.git_output(&["-C", "e2e/assets", "checkout", "--quiet", "--", "a.txt"]);

    // Pinning a new commit reruns the job.
    pin_a_new_commit(&repo, &sub);
    assert_ne!(hash(repo.path()), before);
}

#[test]
fn an_input_inside_a_submodule_counts_its_pin() {
    for input in [
        "e2e/assets/**/*.c",
        "e2e/assets/src/a.c",
        "**/*.c",
        "e2e/other/../assets/src/a.c",
        "e2e//assets/src/a.c",
    ] {
        let (repo, sub) = with_submodule(input);
        let before = hash(repo.path());
        pin_a_new_commit(&repo, &sub);
        assert_ne!(hash(repo.path()), before, "{input}");
    }
}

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

/// The hash is the same with the submodule deinitialised, and changes when a new commit is
/// pinned, checked out or not.
fn same_checked_out_or_not_and_changes_with_the_pin(
    repo: &FixtureRepo,
    sub: &FixtureRepo,
    case: &str,
) {
    let checked_out = hash(repo.path());
    deinit(repo);
    assert_eq!(hash(repo.path()), checked_out, "{case}: deinitialised");

    repo.git_output(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "update",
        "--init",
        "--quiet",
    ]);
    pin_a_new_commit(repo, sub);
    let pinned = hash(repo.path());
    assert_ne!(pinned, checked_out, "{case}: a new pin");
    deinit(repo);
    assert_eq!(
        hash(repo.path()),
        pinned,
        "{case}: a new pin, deinitialised"
    );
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

fn deinit(repo: &FixtureRepo) {
    repo.git_output(&["submodule", "deinit", "--quiet", "--force", "e2e/assets"]);
}

/// cigen adds `**/package.json` to every job's inputs. A pattern cigen adds never reaches
/// inside a submodule, so a job whose own inputs don't reach it ignores a new pin.
#[test]
fn a_pattern_cigen_adds_doesnt_count_a_submodule() {
    let (repo, sub) = with_submodule("/e2e/t.ts");
    let before = hash(repo.path());
    pin_a_new_commit(&repo, &sub);
    assert_eq!(hash(repo.path()), before);
}

/// `explain` lists a submodule an input reaches by its pin, apart from the files it matches.
#[test]
fn explain_shows_a_submodule_by_its_pin() {
    let (repo, _sub) = with_submodule("e2e/**");
    let pin = repo.git_output(&["rev-parse", "HEAD:e2e/assets"]);
    let output = support::cigen()
        .args(["explain", "e2e"])
        .current_dir(repo.path())
        .output()
        .expect("run cigen explain");
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains(&format!("submodule e2e/assets at {}", pin.trim())),
        "{text}"
    );
    assert!(text.contains("e2e/** (1 file, 1 submodule)"), "{text}");
}

#[test]
fn a_submodule_hashes_the_same_checked_out_or_not() {
    let (repo, _sub) = with_submodule("e2e/**");
    let checked_out = hash(repo.path());
    repo.git_output(&["submodule", "deinit", "--quiet", "--force", "e2e/assets"]);
    assert!(repo.path().join("e2e/assets").is_dir());
    assert_eq!(hash(repo.path()), checked_out);

    // Its directory gone altogether, git still knows the pin.
    std::fs::remove_dir(repo.path().join("e2e/assets")).unwrap();
    assert_eq!(hash(repo.path()), checked_out);
}
