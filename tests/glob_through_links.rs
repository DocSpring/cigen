//! #517: an input glob through a tracked link to a directory (`linkdir/**`, `linkdir ->
//! shared/config`) matched no files, as `git ls-files` doesn't descend through a link, so an edit
//! behind the link never reran the job: a false skip, in a full checkout as in a sparse one. A
//! glob that reaches inside a link now lists the link itself, which hashes by where it leads and
//! every tracked file there, the same in both checkouts.
#![cfg(unix)]

mod support;

use std::os::unix::fs::symlink;
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::partial_clone::{PartialClone, git, serve};

fn origin(inputs: &str) -> FixtureRepo {
    with_inputs(&format!("\"{inputs}\""))
}

/// [`origin`] with the job's whole `inputs:` value.
fn with_inputs(inputs: &str) -> FixtureRepo {
    let origin = FixtureRepo::new();
    origin
        .write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!("inputs: {inputs}\nsteps:\n  - run: ls\n"),
        )
        .write("shared/config/app.yml", "one: 1\n")
        .write("shared/config/deep/db.yml", "two: 2\n")
        .write("other/app.yml", "one: 1\n");
    symlink("shared/config", origin.path().join("linkdir")).unwrap();
    serve(&origin);
    origin.commit("initial");
    origin
}

/// `cigen hash --job test` in `dir`, warning of nothing.
fn hash(dir: &Path) -> String {
    let output = support::cigen()
        .current_dir(dir)
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let warned = String::from_utf8_lossy(&output.stderr);
    assert!(!warned.contains("used once"), "{warned}");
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

#[test]
fn an_edit_behind_a_linked_directory_moves_the_hash() {
    // Each glob and a file behind the link it matches, the deep one wherever it can.
    for (inputs, edited) in [
        ("linkdir/**", "deep/db.yml"),
        ("linkdir/*.yml", "app.yml"),
        ("linkdir/deep/db.yml", "deep/db.yml"),
        ("linkdir/**/db.yml", "deep/db.yml"),
    ] {
        let origin = origin(inputs);
        let before = both(&origin);
        change(&origin, |dir| {
            std::fs::write(dir.join("shared/config").join(edited), "changed\n").unwrap();
        });
        assert_ne!(
            before,
            both(&origin),
            "{inputs}: an edit to {edited} behind the link"
        );
    }
}

/// `linkdir/*.yml` matches `linkdir/app.yml` but not `linkdir/deep/db.yml`, as anywhere else:
/// an edit to the deeper file doesn't rerun the job.
#[test]
fn a_glob_through_a_link_matches_as_it_does_elsewhere() {
    let origin = origin("linkdir/*.yml");
    let before = both(&origin);
    change(&origin, |dir| {
        std::fs::write(dir.join("shared/config/deep/db.yml"), "changed\n").unwrap();
    });
    assert_eq!(before, both(&origin));
}

#[test]
fn retargeting_the_link_moves_the_hash() {
    let origin = origin("linkdir/**");
    let before = both(&origin);
    change(&origin, |dir| {
        std::fs::remove_file(dir.join("linkdir")).unwrap();
        symlink("other", dir.join("linkdir")).unwrap();
    });
    assert_ne!(before, both(&origin));
}

/// A glob that can't reach inside the link doesn't count it.
#[test]
fn a_glob_elsewhere_doesnt_count_the_link() {
    let origin = origin("other/**");
    let before = both(&origin);
    change(&origin, |dir| {
        std::fs::write(dir.join("shared/config/app.yml"), "one: 2\n").unwrap();
    });
    assert_eq!(before, both(&origin));
}

/// #524's review: a `**` glob reaches every link's name, but a link to a file has nothing inside
/// it. Counted, every `**` or bare-name input (`Cargo.toml` is `**/Cargo.toml`) would rerun on
/// an edit to any file a link anywhere leads to (`AGENTS.md -> CLAUDE.md`).
#[test]
fn a_link_to_a_file_isnt_counted_by_a_glob_it_doesnt_match() {
    let origin = origin("**/*.yml");
    change(&origin, |dir| {
        std::fs::write(dir.join("CLAUDE.md"), "rules\n").unwrap();
        symlink("CLAUDE.md", dir.join("AGENTS.md")).unwrap();
    });
    let before = both(&origin);
    change(&origin, |dir| {
        std::fs::write(dir.join("CLAUDE.md"), "other rules\n").unwrap();
    });
    assert_eq!(before, both(&origin));
}

/// #524's review, round 3: a glob through a link counts only the files behind it whose path
/// through the link matches, not the whole folder. `**/*.md` reaches inside `linkdir`, which
/// holds no Markdown: an edit there doesn't rerun the job (authentik's `*.go` reached a folder
/// of TypeScript this way).
#[test]
fn a_glob_counts_only_the_files_behind_a_link_it_matches() {
    let origin = origin("**/*.md");
    let before = both(&origin);
    change(&origin, |dir| {
        std::fs::write(dir.join("shared/config/deep/db.yml"), "two: 3\n").unwrap();
    });
    assert_eq!(before, both(&origin), "no Markdown behind the link");
    // A matching file added behind the link changes the list.
    change(&origin, |dir| {
        std::fs::write(dir.join("shared/config/notes.md"), "notes\n").unwrap();
    });
    assert_ne!(before, both(&origin), "a new matching file behind the link");
}

/// #524's review, round 3: an exclude doesn't walk links. Matched through `tools/vendor ->
/// ../shared/lib`, `**/vendor/**` dropped `shared/lib/x.sh`, which `shared/**` names by its own
/// path: an edit there didn't rerun the job. An exclude matches by real path only.
#[test]
fn an_exclude_through_a_link_drops_nothing_the_include_names_directly() {
    let origin = with_inputs("{ include: [\"shared/**\"], exclude: [\"**/vendor/**\"] }");
    change(&origin, |dir| {
        std::fs::create_dir_all(dir.join("shared/lib")).unwrap();
        std::fs::write(dir.join("shared/lib/x.sh"), "echo 1\n").unwrap();
        std::fs::create_dir_all(dir.join("tools")).unwrap();
        symlink("../shared/lib", dir.join("tools/vendor")).unwrap();
    });
    let before = both(&origin);
    change(&origin, |dir| {
        std::fs::write(dir.join("shared/lib/x.sh"), "echo 2\n").unwrap();
    });
    assert_ne!(before, both(&origin));
}

/// A link cigen can't follow (dangling here) has nothing inside: a `**` glob doesn't list it,
/// so creating it doesn't change the hash (mastodon's `public/500.html`).
#[test]
fn a_dangling_link_isnt_listed_by_a_glob_through_it() {
    let origin = origin("**/*.yml");
    let before = both(&origin);
    change(&origin, |dir| {
        symlink("missing/folder", dir.join("dangling")).unwrap();
    });
    assert_eq!(before, both(&origin));
}

/// `cigen explain` lists the files behind the link the glob matches, by their real paths.
#[test]
fn explain_lists_the_files_behind_the_link() {
    let origin = origin("linkdir/**");
    let full = PartialClone::new(&origin, &["/*"], false);
    let output = support::cigen()
        .current_dir(full.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("shared/config/deep/db.yml") && !text.contains("(no files)"),
        "{text}"
    );
}
