//! #539 and #524's round-4 review: what a glob through links to directories counts besides the
//! files it matches there.
//! - The text of each link it matched a file through, so a link added or retargeted onto files
//!   the glob already lists by their real paths reruns the job (a false skip before: a job
//!   reading through the link saw new files and still skipped).
//! - The text of a link out of the repository when the glob's fixed folders reach inside it
//!   (`ext/**`), so a retarget reruns the job, though cigen can't see behind it.
//! - Nothing for the links of a loop (biome's `node_modules` fixtures); a glob still matches round it.
#![cfg(unix)]

mod support;

use std::os::unix::fs::symlink;
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::partial_clone::{PartialClone, git, serve};

fn origin(inputs: &str) -> FixtureRepo {
    let origin = FixtureRepo::new();
    origin
        .write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!("inputs: \"{inputs}\"\nsteps:\n  - run: ls\n"),
        )
        .write("shared/real/r.yml", "r: 1\n")
        .write("other/o.yml", "o: 1\n");
    symlink("missing", origin.path().join("dang")).unwrap();
    serve(&origin);
    origin.commit("initial");
    origin
}

/// `cigen hash --job test` in `dir`.
fn hash(dir: &Path) -> String {
    let output = support::cigen()
        .current_dir(dir)
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The full and sparse hashes, which must agree.
fn both(origin: &FixtureRepo) -> String {
    let full = PartialClone::new(origin, &["/*"], false);
    let sparse = PartialClone::new(origin, &["/.cigen/"], true);
    let full_hash = hash(&full.path());
    assert_eq!(full_hash, hash(&sparse.path()), "full and sparse");
    full_hash
}

fn change(origin: &FixtureRepo, edit: impl FnOnce(&Path)) {
    edit(origin.path());
    git(origin.path(), &["add", "--all"]);
    origin.commit("change");
}

fn relink(dir: &Path, link: &str, target: &str) {
    let _ = std::fs::remove_file(dir.join(link));
    symlink(target, dir.join(link)).unwrap();
}

/// #539's repro: `**/*.yml` lists `shared/real/r.yml` by its own path already. Pointing the
/// dangling `dang` at `shared/real`, or adding `conf -> shared/real`, gives a job reading
/// through the link a new file: the hash moves.
#[test]
fn a_link_onto_files_the_glob_already_lists_moves_the_hash() {
    let origin = origin("**/*.yml");
    let before = both(&origin);
    change(&origin, |dir| relink(dir, "dang", "shared/real"));
    let retargeted = both(&origin);
    assert_ne!(before, retargeted, "a retarget onto listed files");
    change(&origin, |dir| relink(dir, "conf", "shared/real"));
    let added = both(&origin);
    assert_ne!(retargeted, added, "a new link onto listed files");
    change(&origin, |dir| relink(dir, "conf", "other"));
    assert_ne!(added, both(&origin), "a retarget between listed folders");
}

/// A link the glob finds nothing through counts nothing: no hash change from adding one.
#[test]
fn a_link_with_nothing_matching_behind_it_counts_nothing() {
    let origin = origin("**/*.md");
    let before = both(&origin);
    change(&origin, |dir| relink(dir, "conf", "shared/real"));
    assert_eq!(before, both(&origin));
}

/// A link out of the repository that `ext/**` reaches inside: cigen can't see behind it, so its
/// text counts, and a retarget reruns the job. `**/*.yml`, which only might reach it, doesn't
/// count it.
#[test]
fn a_link_out_of_the_repository_counts_its_text_when_the_glob_names_it() {
    for (inputs, moves) in [("ext/**", true), ("**/*.yml", false)] {
        let origin = origin(inputs);
        change(&origin, |dir| relink(dir, "ext", "/nonexistent/one"));
        let before = both(&origin);
        change(&origin, |dir| relink(dir, "ext", "/nonexistent/two"));
        assert_eq!(before != both(&origin), moves, "{inputs}");
    }
}

/// A loop of links to folders (`a/loop -> ../b`, `b/loop -> ../a`) with nothing the glob matches:
/// the walk goes round it to the limit and lists nothing, so the loop changes no glob's hash.
#[test]
fn a_loop_of_links_lists_nothing() {
    let origin = origin("**/*.rs");
    let before = both(&origin);
    change(&origin, |dir| {
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::create_dir_all(dir.join("b")).unwrap();
        std::fs::write(dir.join("a/x.txt"), "x\n").unwrap();
        std::fs::write(dir.join("b/y.txt"), "y\n").unwrap();
        relink(dir, "a/loop", "../b");
        relink(dir, "b/loop", "../a");
    });
    assert_eq!(before, both(&origin));
}

/// `cigen explain` names a link whose text counts.
#[test]
fn explain_names_the_link() {
    let origin = origin("**/*.yml");
    change(&origin, |dir| relink(dir, "dang", "shared/real"));
    let full = PartialClone::new(&origin, &["/*"], false);
    let output = support::cigen()
        .current_dir(full.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("link dang -> shared/real"), "{text}");
}

/// #548's review: a glob that reaches a file only by going round a loop more than once
/// (`d/self/self/*.yml`, with `d/self -> .`) still matches it, so an edit there moves the hash.
#[test]
fn a_glob_round_a_loop_twice_matches_and_moves() {
    for inputs in ["d/self/self/*.yml", "**/self/self/f.yml"] {
        let origin = origin(inputs);
        change(&origin, |dir| {
            std::fs::create_dir_all(dir.join("d")).unwrap();
            std::fs::write(dir.join("d/f.yml"), "f: 1\n").unwrap();
            relink(dir, "d/self", ".");
        });
        let before = both(&origin);
        change(&origin, |dir| {
            std::fs::write(dir.join("d/f.yml"), "f: 2\n").unwrap()
        });
        assert_ne!(before, both(&origin), "{inputs}");
    }
}

/// A folder with two links to itself under a `**` glob would build 2^16 names of each file: the
/// walk stops at its budget, and an edit inside still moves the hash.
#[test]
fn two_links_to_one_folder_dont_blow_up_the_walk() {
    let origin = origin("**/*.yml");
    change(&origin, |dir| {
        std::fs::create_dir_all(dir.join("d")).unwrap();
        std::fs::write(dir.join("d/f.yml"), "f: 1\n").unwrap();
        relink(dir, "d/a", ".");
        relink(dir, "d/b", ".");
    });
    let before = both(&origin);
    change(&origin, |dir| {
        std::fs::write(dir.join("d/f.yml"), "f: 2\n").unwrap()
    });
    assert_ne!(before, both(&origin));
}
