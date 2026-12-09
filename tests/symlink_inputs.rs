//! Tracked symlinks in a job's inputs (#97). git tracks a link's text, and the job reads what it
//! points at, so the hash covers both: re-pointing a link, changing the file it points at (even
//! outside the job's inputs) or adding a file under a directory it points at reruns the job. A
//! dangling link or one that leaves the project hashes by its text, and a loop terminates.
//! Hashing never fails on a link. The same inside a git repository and outside one, and on
//! Windows (the `windows` CI job), where a link is a file or a directory link.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      check:\n        image: ubuntu-latest\n        inputs: [\"src/**\"]\n        steps:\n          - run: make check\n";

fn hash(dir: &Path) -> String {
    let output = support::cigen()
        .args(["hash", "--job", "check"])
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

fn write(dir: &Path, path: &str, contents: &str) {
    let full = dir.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, contents).unwrap();
}

fn link(dir: &Path, path: &str, target: &str) {
    let full = dir.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    // A directory link on Windows is removed as a directory.
    if std::fs::remove_file(&full).is_err() {
        let _ = std::fs::remove_dir(&full);
    }
    symlink(target, &full);
}

#[cfg(unix)]
fn symlink(target: &str, link: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

/// A directory link when the target is a directory now, a file link otherwise (a dangling link,
/// or one in a loop), with Windows' separator, as git for Windows checks links out.
#[cfg(windows)]
fn symlink(target: &str, link: &Path) {
    let target = target.replace('/', "\\");
    let resolved = link.parent().unwrap().join(&target);
    if resolved.is_dir() {
        std::os::windows::fs::symlink_dir(&target, link).unwrap();
    } else {
        std::os::windows::fs::symlink_file(&target, link).unwrap();
    }
}

/// `src/` (the job's input) holds a link to a file and a link to a directory, both outside it.
fn tree(dir: &Path) {
    write(dir, "cigen.yml", CONFIG);
    write(dir, "src/lib.rs", "lib");
    write(dir, "shared/data.txt", "one");
    write(dir, "shared/other.txt", "other");
    write(dir, "fixtures/a.txt", "a");
    link(dir, "src/data", "../shared/data.txt");
    link(dir, "src/fixtures", "../fixtures");
}

/// Hashes before and after `change`, in a git repository with everything tracked and in a plain
/// directory, and says whether the hash changed in each.
fn changes_hash(change: impl Fn(&Path)) -> (bool, bool) {
    let repo = FixtureRepo::new();
    tree(repo.path());
    repo.commit("tree");
    let before = hash(repo.path());
    change(repo.path());
    repo.commit("change");
    let in_git = before != hash(repo.path());

    let dir = tempfile::tempdir().unwrap();
    tree(dir.path());
    let before = hash(dir.path());
    change(dir.path());
    let outside_git = before != hash(dir.path());
    (in_git, outside_git)
}

#[test]
fn links_to_a_file_and_a_directory_hash() {
    let repo = FixtureRepo::new();
    tree(repo.path());
    repo.commit("tree");
    let first = hash(repo.path());
    assert_eq!(first, hash(repo.path()), "the hash is stable");
}

#[test]
fn re_pointing_a_link_changes_the_hash() {
    assert_eq!(
        changes_hash(|dir| link(dir, "src/data", "../shared/other.txt")),
        (true, true)
    );
    assert_eq!(
        changes_hash(|dir| link(dir, "src/fixtures", "../shared")),
        (true, true)
    );
}

#[test]
fn changing_the_file_a_link_points_at_changes_the_hash() {
    // `shared/` isn't in the job's inputs; only the link in `src/` is.
    assert_eq!(
        changes_hash(|dir| write(dir, "shared/data.txt", "two")),
        (true, true)
    );
    assert_eq!(
        changes_hash(|dir| write(dir, "fixtures/a.txt", "changed")),
        (true, true)
    );
}

#[test]
fn adding_a_file_under_a_linked_directory_changes_the_hash() {
    assert_eq!(
        changes_hash(|dir| write(dir, "fixtures/b.txt", "b")),
        (true, true)
    );
}

#[test]
fn a_dangling_link_and_one_outside_the_project_hash_by_their_text() {
    let outside = tempfile::tempdir().unwrap();
    write(outside.path(), "secret.txt", "outside");
    let outside_file = outside.path().join("secret.txt");
    let outside_file = outside_file.to_str().unwrap().to_string();
    assert_eq!(
        changes_hash(|dir| link(dir, "src/missing", "../nowhere.txt")),
        (true, true),
        "adding a dangling link"
    );
    assert_eq!(
        changes_hash(|dir| link(dir, "src/outside", &outside_file)),
        (true, true),
        "adding a link that leaves the project"
    );

    // Re-pointing a dangling link changes the hash; a file outside the project doesn't count.
    let repo = FixtureRepo::new();
    tree(repo.path());
    link(repo.path(), "src/missing", "../nowhere.txt");
    link(repo.path(), "src/outside", &outside_file);
    repo.commit("tree");
    let before = hash(repo.path());
    write(outside.path(), "secret.txt", "changed");
    assert_eq!(before, hash(repo.path()));
    link(repo.path(), "src/missing", "../elsewhere.txt");
    repo.commit("re-point");
    assert_ne!(before, hash(repo.path()));
}

#[test]
fn a_link_loop_terminates() {
    for (path, target) in [
        // A link to its own directory, and to the project root.
        ("src/self", "."),
        ("src/up", ".."),
        // Two links pointing at each other, which never resolve.
        ("src/a", "b"),
    ] {
        let repo = FixtureRepo::new();
        tree(repo.path());
        link(repo.path(), path, target);
        if path == "src/a" {
            link(repo.path(), "src/b", "a");
        }
        repo.commit("loop");
        let first = hash(repo.path());
        assert_eq!(first, hash(repo.path()), "{path}");
    }
}

/// A project below the repository root links to a sibling directory of the repository: that's
/// inside the repository, so a change there reruns the project's jobs.
#[test]
fn a_project_below_the_repository_root_follows_links_into_the_rest_of_it() {
    let repo = FixtureRepo::new();
    write(repo.path(), "app/cigen.yml", CONFIG);
    write(repo.path(), "app/src/lib.rs", "lib");
    write(repo.path(), "shared/x.txt", "one");
    write(repo.path(), "shared/dir/y.txt", "y");
    link(repo.path(), "app/src/x", "../../shared/x.txt");
    link(repo.path(), "app/src/dir", "../../shared/dir");
    repo.commit("tree");
    let app = repo.path().join("app");
    let before = hash(&app);
    write(repo.path(), "shared/x.txt", "two");
    repo.commit("change the linked file");
    let after_file = hash(&app);
    assert_ne!(before, after_file, "a linked file in a sibling directory");
    write(repo.path(), "shared/dir/z.txt", "z");
    repo.commit("add a file under the linked directory");
    assert_ne!(after_file, hash(&app), "a linked directory in a sibling");
}

/// Re-pointing the middle link of a chain at a file with the same content still changes the
/// hash: tools resolve paths relative to the real file, so where it lands matters.
#[test]
fn re_pointing_a_chain_to_an_identical_file_changes_the_hash() {
    let repo = FixtureRepo::new();
    tree(repo.path());
    write(repo.path(), "shared/copy.txt", "one");
    link(repo.path(), "shared/middle", "data.txt");
    link(repo.path(), "src/chain", "../shared/middle");
    repo.commit("tree");
    let before = hash(repo.path());
    link(repo.path(), "shared/middle", "copy.txt");
    repo.commit("re-point the middle link");
    assert_ne!(before, hash(repo.path()));
}

/// Packages that link to each other (as a monorepo's `node_modules` do) and links to the root,
/// one per package.
fn interlinked(packages: usize) -> FixtureRepo {
    let repo = FixtureRepo::new();
    tree(repo.path());
    for package in 0..packages {
        write(repo.path(), &format!("packages/p{package}/index.js"), "x");
        for other in (0..packages).filter(|other| *other != package) {
            link(
                repo.path(),
                &format!("packages/p{package}/deps/p{other}"),
                &format!("../../p{other}"),
            );
        }
        link(repo.path(), &format!("src/root{package}"), "..");
        link(
            repo.path(),
            &format!("src/p{package}"),
            &format!("../packages/p{package}"),
        );
    }
    repo.commit("tree");
    repo
}

/// The hash of `dir`, and how many git processes computing it ran (`GIT_TRACE`).
fn traced_hash(dir: &Path) -> (String, usize) {
    let trace = tempfile::NamedTempFile::new().unwrap();
    let output = support::cigen()
        .args(["hash", "--job", "check"])
        .current_dir(dir)
        .env("GIT_TRACE", trace.path())
        .output()
        .expect("run cigen hash");
    assert!(output.status.success(), "{output:?}");
    let text = std::fs::read_to_string(trace.path()).unwrap();
    let gits = text
        .lines()
        .filter(|line| line.contains("trace: built-in: git ") || line.contains("trace: exec:"))
        .count();
    (String::from_utf8(output.stdout).unwrap(), gits)
}

/// Interlinked packages hash each directory once, and the repository's tracked files are listed
/// once, so the work doesn't grow with the links (#486): the git processes are as many with 12
/// packages, 144 links between them, as with 3. It counts work rather than time, which a loaded
/// machine stretches; the old walk, which followed every link, overflowed the stack here.
#[test]
fn many_links_between_directories_hash_quickly() {
    let (_, few) = traced_hash(interlinked(3).path());
    let repo = interlinked(12);
    let (before, many) = traced_hash(repo.path());
    assert_eq!(many, few, "git processes with 12 packages and with 3");
    write(repo.path(), "packages/p7/index.js", "changed");
    repo.commit("change one package");
    assert_ne!(before, traced_hash(repo.path()).0);
}
