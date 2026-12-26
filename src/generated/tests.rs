use super::{Mark, SCRIPT_MARKER, header, mark, orphans, remove, source, stamp};

fn generated(source: &str) -> String {
    format!("{}name: CI\n", header(source, ""))
}

fn script() -> String {
    format!("#!/bin/sh\n{SCRIPT_MARKER}# Does a thing.\nset -e\n")
}

fn tree() -> (tempfile::TempDir, impl Fn(&str, &str)) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let write = move |path: &str, content: &str| {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
    };
    (dir, write)
}

#[test]
fn workflows_and_circleci_configs_get_the_header_and_nothing_else_does() {
    let stamped = stamp(
        ".github/workflows/ci.yml",
        "name: CI\n",
        "ci/.cigen",
        " --config x",
    );
    assert_eq!(
        stamped,
        format!("{}name: CI\n", header("ci/.cigen", " --config x"))
    );
    for path in [
        ".github/workflows/docs.yaml",
        ".circleci/config.yml",
        ".circleci/main.yml",
        ".circleci/ungated.yml",
        ".circleci/graph.yml",
    ] {
        assert!(
            stamp(path, "x\n", ".cigen", "").starts_with(super::MARKER),
            "{path}"
        );
    }
    for path in [
        ".github/cigen/record.sh",
        ".github/workflows/nested/ci.yml",
        "ci.yml",
    ] {
        assert_eq!(stamp(path, "x\n", ".cigen", ""), "x\n", "{path}");
    }
}

#[test]
fn a_headed_file_is_marked_with_the_source_its_header_names() {
    let ours = Some(Mark::Config("ci/.cigen".into()));
    assert_eq!(
        mark(".github/workflows/ci.yml", &generated("ci/.cigen")),
        ours
    );
    assert_eq!(mark(".circleci/main.yml", &generated("ci/.cigen")), ours);
    // A CRLF checkout of the same file.
    let crlf = generated("ci/.cigen").replace('\n', "\r\n");
    assert_eq!(mark(".github/workflows/ci.yml", &crlf), ours);
}

#[test]
fn a_file_without_the_header_where_cigen_puts_it_is_never_marked() {
    assert_eq!(mark(".github/workflows/deploy.yml", "name: Deploy\n"), None);
    let later = format!("# mine\n{}", generated(".cigen"));
    assert_eq!(mark(".github/workflows/ci.yml", &later), None);
    for path in [
        ".github/workflows/nested/ci.yml",
        ".github/workflows/ci.json",
        ".github/actions/setup/action.yml",
        ".circleci/other.yml",
    ] {
        assert_eq!(mark(path, &generated(".cigen")), None, "{path}");
    }
}

#[test]
fn a_script_is_marked_only_by_the_script_marker() {
    assert_eq!(
        mark(".github/cigen/record.sh", &script()),
        Some(Mark::Script)
    );
    let attributes = format!("{SCRIPT_MARKER}# Keeps LF.\n* text eol=lf\n");
    assert_eq!(
        mark(".github/cigen/.gitattributes", &attributes),
        Some(Mark::Script)
    );
    assert_eq!(
        mark(".github/cigen/mine.sh", "#!/bin/sh\necho mine\n"),
        None
    );
    assert_eq!(mark(".github/cigen/notes.txt", ""), None);
    let later = format!("#!/bin/sh\n# mine\n{SCRIPT_MARKER}");
    assert_eq!(mark(".github/cigen/x.sh", &later), None);
}

#[test]
fn orphans_are_this_configs_marked_files_it_no_longer_writes() {
    let (dir, write) = tree();
    write(".github/workflows/ci.yml", &generated(".cigen"));
    write(".github/workflows/old.yml", &generated(".cigen"));
    write(".github/workflows/deploy.yml", "name: Deploy\n");
    write(".github/cigen/retired.sh", &script());
    write(".github/cigen/sub/gone.sh", &script());
    write(".github/cigen/mine.sh", "#!/bin/sh\n");
    write(".circleci/config.yml", &generated(".cigen"));
    write(".circleci/main.yml", "version: 2.1\n");
    let found = orphans(dir.path(), ".cigen", &[".github/workflows/ci.yml"]).unwrap();
    assert_eq!(
        found.paths,
        [
            ".circleci/config.yml",
            ".github/cigen/retired.sh",
            ".github/cigen/sub/gone.sh",
            ".github/workflows/old.yml",
        ]
    );
    assert!(found.symlinks.is_empty());
    assert!(
        orphans(tempfile::tempdir().unwrap().path(), ".cigen", &[])
            .unwrap()
            .paths
            .is_empty()
    );
}

#[test]
fn configs_sharing_a_directory_never_take_each_others_files() {
    let (dir, write) = tree();
    write(".github/workflows/root.yml", &generated(".cigen"));
    write(".github/workflows/app.yml", &generated("app/.cigen"));
    write(".github/cigen/record.sh", &script());
    let root = orphans(dir.path(), ".cigen", &[]).unwrap();
    // The other config may still run the script, so it stays.
    assert_eq!(root.paths, [".github/workflows/root.yml"]);
    let app = orphans(dir.path(), "app/.cigen", &[]).unwrap();
    assert_eq!(app.paths, [".github/workflows/app.yml"]);
}

#[cfg(unix)]
#[test]
fn another_case_is_the_same_file_only_when_the_filesystem_says_so() {
    let (dir, write) = tree();
    write(".github/workflows/CI.yml", &generated(".cigen"));
    // On a case-sensitive filesystem, `ci.yml` is another file, and `CI.yml` an orphan.
    let found = orphans(dir.path(), ".cigen", &[".github/workflows/ci.yml"]).unwrap();
    assert_eq!(found.paths, [".github/workflows/CI.yml"]);
    // Where both names reach one file (a case-insensitive filesystem; a hard link here), it's
    // the file cigen writes.
    let workflows = dir.path().join(".github/workflows");
    std::fs::hard_link(workflows.join("CI.yml"), workflows.join("ci.yml")).unwrap();
    let found = orphans(dir.path(), ".cigen", &[".github/workflows/ci.yml"]).unwrap();
    assert!(found.paths.is_empty(), "{found:?}");
}

#[test]
fn a_hand_edited_source_still_names_its_config() {
    let edited = generated(".cigen").replace("# Source: .cigen\n", "# Source: ./.cigen  \n");
    assert_eq!(
        mark(".github/workflows/ci.yml", &edited),
        Some(Mark::Config(".cigen".into()))
    );
}

#[cfg(unix)]
#[test]
fn nothing_behind_a_symlink_is_scanned() {
    use std::os::unix::fs::symlink;
    let (outside, write_outside) = tree();
    write_outside("scripts/precious.sh", &script());
    write_outside("workflows/victim.yml", &generated(".cigen"));
    write_outside("config.yml", &generated(".cigen"));
    let (dir, write) = tree();
    write(".github/workflows/ci.yml", &generated(".cigen"));
    std::fs::create_dir_all(dir.path().join(".circleci")).unwrap();
    symlink(
        outside.path().join("scripts"),
        dir.path().join(".github/cigen"),
    )
    .unwrap();
    symlink(
        outside.path().join("workflows/victim.yml"),
        dir.path().join(".github/workflows/linked.yml"),
    )
    .unwrap();
    symlink(
        outside.path().join("config.yml"),
        dir.path().join(".circleci/config.yml"),
    )
    .unwrap();
    let found = orphans(dir.path(), ".cigen", &[]).unwrap();
    assert_eq!(found.paths, [".github/workflows/ci.yml"]);
    assert_eq!(found.symlinks, [".github/cigen"]);

    let (linked, write) = tree();
    write("real/workflows/old.yml", &generated(".cigen"));
    std::fs::create_dir_all(linked.path().join(".github")).unwrap();
    symlink(
        linked.path().join("real/workflows"),
        linked.path().join(".github/workflows"),
    )
    .unwrap();
    let found = orphans(linked.path(), ".cigen", &[]).unwrap();
    assert!(found.paths.is_empty(), "{found:?}");
    assert_eq!(found.symlinks, [".github/workflows"]);
}

#[test]
fn the_source_is_the_configs_path_from_the_output_directory() {
    let (dir, write) = tree();
    write("ci/.cigen/config.yml", "");
    write("ci/cigen.yml", "");
    write(".cigen/config.yml", "");
    let root = dir.path();
    assert_eq!(source(&root.join(".cigen"), root).unwrap(), ".cigen");
    assert_eq!(source(&root.join("ci/.cigen"), root).unwrap(), "ci/.cigen");
    // Outside the output directory, which doesn't exist yet.
    assert_eq!(
        source(&root.join("ci/cigen.yml"), &root.join("out/x")).unwrap(),
        "../../ci/cigen.yml"
    );
    assert_eq!(
        source(&root.join("./ci/../ci/cigen.yml"), &root.join(".")).unwrap(),
        "ci/cigen.yml"
    );
}

#[cfg(unix)]
#[test]
fn a_directory_reached_through_a_symlink_gives_the_same_source() {
    let (dir, write) = tree();
    write("repo/.cigen/config.yml", "");
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(dir.path().join("repo"), &link).unwrap();
    let config = dir.path().join("repo/.cigen");
    assert_eq!(source(&config, &link).unwrap(), ".cigen");
    assert_eq!(
        source(&link.join(".cigen"), &dir.path().join("repo")).unwrap(),
        ".cigen"
    );
}

/// `ln/..` is where the OS takes it: the parent of `ln`'s target, not the directory holding `ln`.
#[cfg(unix)]
#[test]
fn a_parent_after_a_symlink_is_the_targets_parent() {
    let (dir, write) = tree();
    write("a/.cigen/config.yml", "");
    write("a/deep/x", "");
    write("b/.cigen/config.yml", "");
    let root = dir.path();
    std::os::unix::fs::symlink(root.join("a/deep"), root.join("b/ln")).unwrap();
    let a = root.join("a");
    assert_eq!(source(&root.join("b/ln/../.cigen"), &a).unwrap(), ".cigen");
    assert_eq!(source(&root.join("b/.cigen"), &a).unwrap(), "../b/.cigen");
    // An output directory not made yet, under the link: `b/ln/../new` is `a/new`.
    assert_eq!(
        source(&a.join(".cigen"), &root.join("b/ln/../new")).unwrap(),
        "../.cigen"
    );
}

#[test]
fn removing_a_script_removes_the_directories_it_left_empty() {
    let (dir, write) = tree();
    write(".github/cigen/keep.sh", &script());
    write(".github/cigen/a/b/gone.sh", &script());
    remove(dir.path(), ".github/cigen/a/b/gone.sh").unwrap();
    assert!(!dir.path().join(".github/cigen/a").exists());
    assert!(dir.path().join(".github/cigen/keep.sh").exists());
    remove(dir.path(), ".github/cigen/keep.sh").unwrap();
    // The scripts directory itself stays.
    assert!(dir.path().join(".github/cigen").is_dir());
}
