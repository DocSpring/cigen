//! Input excludes (#346): `{ include: [...], exclude: [...] }` leaves the excluded files out of
//! a job's hash, and nothing else. A false skip is the worst bug cigen can have, so each case
//! that should rerun changes a file and asserts the hash moves: a file no exclude covers, a new
//! directory nothing lists, a file a step runs, a group's other include.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

/// A one-job config whose `inputs:` is `inputs` and whose step is `run`.
fn config(inputs: &str, run: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      check:\n        image: ubuntu-latest\n        inputs: {inputs}\n        steps:\n          - run: {run}\n"
    )
}

fn hash(dir: &Path) -> String {
    let output = support::cigen()
        .args(["hash", "--job", "check"])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// A repository with core code, plugins, docs and a script under plugins/.
fn project(cigen: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", cigen)
        .write("src/main.rs", "fn main() {}\n")
        .write("plugins/chat/plugin.rb", "# chat\n")
        .write("plugins/poll/plugin.rb", "# poll\n")
        .write("plugins/tool.sh", "echo tool\n")
        .write("docs/guide.md", "# guide\n");
    repo.commit("tree");
    repo
}

/// `change` committed: whether the hash moved.
fn moves(repo: &FixtureRepo, path: &str) -> bool {
    let before = hash(repo.path());
    repo.write(path, &format!("changed {}\n", repo.rev("HEAD")));
    repo.commit(&format!("change {path}"));
    before != hash(repo.path())
}

const CORE: &str = "{ include: ['**'], exclude: ['plugins/**', 'docs/**'] }";

#[test]
fn an_excluded_file_changing_keeps_the_hash() {
    let repo = project(&config(CORE, "make check"));
    assert!(!moves(&repo, "plugins/chat/plugin.rb"));
    assert!(!moves(&repo, "docs/guide.md"));
}

/// The false skip to guard against: a file no exclude covers still reruns the job.
#[test]
fn a_file_no_exclude_covers_still_reruns() {
    let repo = project(&config(CORE, "make check"));
    assert!(moves(&repo, "src/main.rs"));
    assert!(moves(&repo, "cigen.yml.notes"));
}

/// The case writing out the complement gets wrong: a new top-level directory that nothing
/// lists is an input, since everything is unless excluded.
#[test]
fn a_new_directory_nothing_lists_reruns() {
    let repo = project(&config(CORE, "make check"));
    assert!(moves(&repo, "newdir/lib.rs"));
}

/// Excludes touch only declared globs: a file a step runs stays an input inside an exclude.
#[test]
fn a_file_a_step_runs_inside_an_exclude_still_reruns() {
    let repo = project(&config(CORE, "sh plugins/tool.sh"));
    assert!(moves(&repo, "plugins/tool.sh"));
    assert!(!moves(&repo, "plugins/poll/plugin.rb"));
}

/// A group's exclude removes files only from that group's own includes.
#[test]
fn a_groups_exclude_leaves_the_jobs_other_includes() {
    let groups = format!("input_groups:\n  core: {CORE}\n");
    let cigen = groups + &config("['@core', 'plugins/chat/**']", "make check");
    let repo = project(&cigen);
    assert!(moves(&repo, "plugins/chat/plugin.rb"));
    assert!(!moves(&repo, "plugins/poll/plugin.rb"));
    assert!(moves(&repo, "src/main.rs"));
}

/// The job's own exclude removes files from its groups too.
#[test]
fn a_jobs_exclude_reaches_into_its_groups() {
    let groups = "input_groups:\n  all: ['**']\n";
    let inputs = "{ include: ['@all'], exclude: ['docs/**'] }";
    let repo = project(&format!("{groups}{}", config(inputs, "make check")));
    assert!(!moves(&repo, "docs/guide.md"));
    assert!(moves(&repo, "plugins/poll/plugin.rb"));
}

/// The list form and the mapping form with no exclude hash alike, so moving to the mapping
/// reruns nothing. Adding an exclude changes the hash once, then it's stable.
#[test]
fn the_mapping_form_without_an_exclude_changes_no_hash() {
    let forms = [
        "'src/**'",
        "['src/**']",
        "{ include: ['src/**'] }",
        "{ include: [src/**] }",
    ];
    let hashes: Vec<String> = forms
        .iter()
        .map(|inputs| hash(project(&config(inputs, "make check")).path()))
        .collect();
    assert!(
        hashes.iter().all(|h| h == &hashes[0]),
        "{forms:?} {hashes:?}"
    );
    let excluded = project(&config(
        "{ include: ['src/**'], exclude: ['src/gen/**'] }",
        "make check",
    ));
    let once = hash(excluded.path());
    assert_ne!(once, hashes[0]);
    assert_eq!(once, hash(excluded.path()));
}

/// A `[!x]` class is a negated character class, not an exclude: it still matches.
#[test]
fn a_negated_character_class_still_matches() {
    let repo = project(&config("['docs/[!x]*.md']", "make check"));
    assert!(moves(&repo, "docs/guide.md"));
    assert!(!moves(&repo, "docs/xtra.md"));
}

/// An exclude that covers a submodule's whole path drops its pin; one that reaches only partly
/// inside keeps it, as an include reaching inside counts it.
#[test]
fn a_submodule_leaves_only_when_an_exclude_covers_its_path() {
    use support::submodule::{pin_a_new_commit, with_submodule_config};
    let cigen = |exclude: &str| {
        format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      e2e:\n        image: ubuntu-latest\n        inputs: {{ include: ['**'], exclude: ['{exclude}'] }}\n        steps:\n          - run: make e2e\n"
        )
    };
    let pinned = |exclude: &str| {
        let (repo, sub) = with_submodule_config(&cigen(exclude));
        let before = support::submodule::hash(repo.path());
        pin_a_new_commit(&repo, &sub);
        before != support::submodule::hash(repo.path())
    };
    assert!(!pinned("e2e/assets"), "whole path");
    assert!(!pinned("e2e/**"), "a directory above");
    assert!(pinned("e2e/assets/src/*.c"), "partly inside");
}

/// An exclude with a `/` before its end is anchored to the root, as in gitignore: `/docs` and
/// `docs/**` leave `docs/` out and keep a nested `src/app/docs/`, whose changes rerun the job.
/// One with no `/` (`docs`), or only a trailing one (`docs/`), leaves out every `docs` at any
/// depth.
#[test]
fn an_anchored_exclude_keeps_a_nested_directory_of_the_same_name() {
    let nested = |exclude: &str| {
        let inputs = format!("{{ include: ['**'], exclude: ['{exclude}'] }}");
        let repo = project(&config(&inputs, "make check"));
        repo.write("src/app/docs/x.md", "# x\n");
        repo.commit("nested docs");
        assert!(!moves(&repo, "docs/guide.md"), "{exclude}");
        moves(&repo, "src/app/docs/x.md")
    };
    assert!(nested("/docs"));
    assert!(nested("docs/**"));
    assert!(!nested("docs"));
    assert!(!nested("docs/"));
}

/// Unlike gitignore, a trailing `/` doesn't limit an exclude to directories (the docs say so).
#[test]
fn a_trailing_slash_exclude_also_drops_a_plain_file() {
    let repo = project(&config(
        "{ include: ['**'], exclude: ['docs/'] }",
        "make check",
    ));
    repo.write("src/docs", "plain file\n");
    repo.commit("plain docs file");
    assert!(!moves(&repo, "src/docs"));
}

/// `exclude:` with no value (`~`, `null`) means no excludes, as it always has.
#[test]
fn a_null_exclude_means_none() {
    for null in ["", "~", "null"] {
        let inputs = format!("{{ include: ['**'], exclude: {null} }}");
        let repo = project(&config(&inputs, "make check"));
        assert!(moves(&repo, "docs/guide.md"), "{null:?}");
    }
}
