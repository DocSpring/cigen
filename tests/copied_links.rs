//! #580: a copy, move or hard link of a link is another link, whose text reads from its new
//! place. `ln -s ../.. tools/sub/up` and then `cp -P tools/sub/up up4` makes `up4` lead two
//! folders above the project, so `echo hi > up4/x.log` writes outside it with no `..` in the
//! path, and the job skipped. Such a destination is now one of the job's links, and a path
//! through it makes the job always run.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::{fixture, step};

/// Whatever refuses it, the job always runs.
const RUNS: &str = "this hash is used once";

fn explained(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A command after a copy in the same step is refused already, so each case splits it into
/// steps: the link, the copy, the write.
#[test]
fn a_path_through_a_copy_of_a_link_always_runs() {
    for (copy, write) in [
        ("cp -P tools/sub/up up4", "echo hi > up4/x.log"),
        ("cp -a tools/sub/up up4", "echo hi > up4/x.log"),
        ("cp -d tools/sub/up up4", "echo hi > up4/x.log"),
        ("mv tools/sub/up up4", "echo hi > up4/x.log"),
        ("rsync -a tools/sub/up up4", "echo hi > up4/x.log"),
        ("ln tools/sub/up up4", "echo hi > up4/x.log"),
        ("cp -P -t src tools/sub/up", "cd src/up && echo hi > x.log"),
    ] {
        let steps = format!(
            "{}{}{}",
            step("'ln -s ../.. tools/sub/up'"),
            step(&format!("'{copy}'")),
            step(&format!("'{write}'"))
        );
        let explained = explained(&fixture("", "", &steps));
        assert!(explained.contains(RUNS), "{steps}: {explained}");
    }
}

/// A folder copied with the job's link in it holds a copy of the link.
#[test]
fn a_path_through_a_link_in_a_copied_folder_always_runs() {
    let steps = format!(
        "{}{}{}",
        step("'ln -s ../.. tools/sub/up'"),
        step("'cp -a tools/sub out'"),
        step("'echo hi > out/up/x.log'")
    );
    let explained = explained(&fixture("", "", &steps));
    assert!(explained.contains(RUNS), "{explained}");
}

/// A link the checkout has, copied, leads from the copy's place too.
#[test]
fn a_copy_of_a_checked_out_link_is_a_link() {
    let steps = format!(
        "{}{}",
        step("'cp -P tools/sub/up up4'"),
        step("'echo hi > up4/x.log'")
    );
    let repo = fixture("", "", &steps);
    std::os::unix::fs::symlink("../..", repo.path().join("tools/sub/up")).unwrap();
    repo.commit("a link up");
    let explained = explained(&repo);
    assert!(explained.contains(RUNS), "{explained}");
}

/// A disk that ignores case (macOS, Windows) reads `tools/sub/UP` as `tools/sub/up`.
#[test]
fn a_made_link_is_matched_in_any_case() {
    let steps = step("'ln -s ../.. tools/sub/UP && echo hi > tools/sub/up/x.log'");
    let explained = explained(&fixture("", "", &steps));
    assert!(explained.contains(RUNS), "{explained}");
}

/// A copy of no link adds none.
#[test]
fn a_copy_of_a_folder_without_links_adds_none() {
    let steps = step("'cp -a tools/sub out && cat out/README.md'");
    let explained = explained(&fixture("", "", &steps));
    assert!(!explained.contains("symbolic link"), "{explained}");
}

/// A folder holding a link the checkout has, copied or moved, holds a copy of the link (#587
/// review): `tools/sub/up -> ../..`, then `cp -a tools/sub x`, makes `x/up`.
#[test]
fn a_copy_of_a_folder_holding_a_checked_out_link_always_runs() {
    for (copy, write) in [
        ("cp -a tools/sub x", "echo hi > x/up/q.log"),
        ("cp -r tools/sub x", "echo hi > x/up/q.log"),
        ("cp -R tools/sub/. x", "echo hi > x/up/q.log"),
        ("mv tools/sub x", "echo hi > x/up/q.log"),
        ("rsync -a tools/sub/ x/", "echo hi > x/up/q.log"),
        ("rsync -a tools/sub x/", "echo hi > x/sub/up/q.log"),
        ("cp -a tools x", "echo hi > x/sub/up/q.log"),
    ] {
        let steps = format!(
            "{}{}",
            step(&format!("'{copy}'")),
            step(&format!("'{write}'"))
        );
        let repo = fixture("", "", &steps);
        std::os::unix::fs::symlink("../..", repo.path().join("tools/sub/up")).unwrap();
        repo.commit("a link up");
        let explained = explained(&repo);
        assert!(explained.contains(RUNS), "{copy}: {explained}");
    }
}

/// A folder named through a committed folder link holds the links the folder it leads to holds
/// (#587 review): `ln -s tools lt`, then `cp -a lt/sub x` copies `tools/sub/up`.
#[test]
fn a_copy_of_a_folder_named_through_a_link_always_runs() {
    for (copy, write) in [
        ("cp -a lt/sub x", "echo hi > x/up/q.log"),
        ("cp -a Tools/Sub x", "echo hi > x/up/q.log"),
    ] {
        let steps = format!(
            "{}{}",
            step(&format!("'{copy}'")),
            step(&format!("'{write}'"))
        );
        let repo = fixture("", "", &steps);
        std::os::unix::fs::symlink("../..", repo.path().join("tools/sub/up")).unwrap();
        std::os::unix::fs::symlink("tools", repo.path().join("lt")).unwrap();
        repo.commit("links");
        let explained = explained(&repo);
        assert!(explained.contains(RUNS), "{copy}: {explained}");
    }
}

/// The outer index doesn't list a submodule's files, so a copy of one, or of a folder in one,
/// may copy a link (#587 review).
#[test]
fn a_copy_of_a_submodule_always_runs() {
    let source = support::fixture_repo::FixtureRepo::new();
    source.write("s/f.txt", "1\n");
    source.commit("source");
    for (copy, write) in [
        ("cp -a vendor/sub x", "echo hi > x/up/q.log"),
        ("rsync -a vendor/sub/s/ x/", "echo hi > x/up/q.log"),
        ("cp -a vendor x", "echo hi > x/sub/up/q.log"),
    ] {
        let steps = format!(
            "{}{}",
            step(&format!("'{copy}'")),
            step(&format!("'{write}'"))
        );
        let repo = fixture("", "", &steps);
        let url = source.path().to_str().unwrap();
        let add = [
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            url,
            "vendor/sub",
        ];
        repo.git_output(&add);
        repo.commit("a submodule");
        let explained = explained(&repo);
        assert!(explained.contains(RUNS), "{copy}: {explained}");
    }
}
