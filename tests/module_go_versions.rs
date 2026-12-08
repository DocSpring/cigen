//! Every input that picks the Go version or the modules moves the `go` module's job hash (#448):
//! `go.mod`'s `go` and `toolchain` lines, `.go-version`, `go.sum`, `go.work` and its modules,
//! a local `replace` target, the module's `version:`, and the release a line resolves to. An
//! unrelated commit keeps it. Through `cigen hash`, with the release list in a local file.

mod support;

use support::go::*;

#[test]
fn the_go_line_moves_the_hash() {
    moves("go line", &files(""), &|repo| {
        repo.write("go.mod", "module example.com/demo\n\ngo 1.24\n");
    });
}

#[test]
fn the_toolchain_line_moves_the_hash() {
    moves("toolchain line", &files(""), &|repo| {
        repo.write(
            "go.mod",
            "module example.com/demo\n\ngo 1.23\n\ntoolchain go1.23.4\n",
        );
    });
}

#[test]
fn the_go_version_file_moves_the_hash() {
    moves(".go-version", &files(""), &|repo| {
        repo.write(".go-version", "1.24.1\n");
    });
}

#[test]
fn go_sum_moves_the_hash() {
    moves("go.sum", &files(""), &|repo| {
        repo.write("go.sum", "example.com/dep v1.0.1 h1:def=\n");
    });
}

#[test]
fn a_workspace_and_its_modules_move_the_hash() {
    let workspace = || {
        let repo = files("");
        repo.write("go.work", "go 1.23\n\nuse (\n\t.\n\t./lib\n)\n")
            .write("lib/go.mod", "module example.com/lib\n\ngo 1.23\n");
        repo
    };
    moves("go.work", &workspace(), &|repo| {
        repo.write("go.work", "go 1.24\n\nuse (\n\t.\n\t./lib\n)\n");
    });
    moves("go.work.sum", &workspace(), &|repo| {
        repo.write("go.work.sum", "example.com/tool v1.0.0 h1:ghi=\n");
    });
    moves("lib/go.mod", &workspace(), &|repo| {
        repo.write(
            "lib/go.mod",
            "module example.com/lib\n\ngo 1.23\n\nrequire example.com/dep v1.0.0\n",
        );
    });
    moves("lib/go.sum", &workspace(), &|repo| {
        repo.write("lib/go.sum", "example.com/dep v1.0.0 h1:abc=\n");
    });
}

#[test]
fn a_local_replacement_moves_the_hash() {
    let repo = files("");
    repo.write(
        "go.mod",
        "module example.com/demo\n\ngo 1.23\n\nreplace example.com/dep => ./third_party/dep\n",
    )
    .write(
        "third_party/dep/go.mod",
        "module example.com/dep\n\ngo 1.23\n",
    );
    moves("third_party/dep/go.mod", &repo, &|repo| {
        repo.write(
            "third_party/dep/go.mod",
            "module example.com/dep\n\ngo 1.23\n\nrequire example.com/x v1.0.0\n",
        );
    });
}

#[test]
fn the_version_parameter_moves_the_hash() {
    moves("version:", &files(": { version: \"1.23\" }"), &|repo| {
        repo.write(
            ".cigen/workflows/ci/jobs/test.yml",
            &job(": { version: \"1.24\" }"),
        );
    });
}

#[test]
fn the_resolved_release_moves_the_hash_and_an_unrelated_commit_doesnt() {
    let repo = files("");
    repo.generate();
    repo.commit("initial");
    let before = hash_in(&repo);
    repo.write("README.md", "# demo\n");
    repo.commit("docs");
    assert_eq!(before, hash_in(&repo), "an unrelated commit keeps the hash");
    let newer = hash_with(&repo, &["go1.24.1", "go1.23.5", "go1.23.4"]);
    assert_ne!(before, newer, "a new 1.23 release moves the hash");
    // A release outside the line doesn't.
    assert_eq!(
        before,
        hash_with(&repo, &["go1.25.0", "go1.24.1", "go1.23.4"])
    );
}

/// A file git ignores isn't in CI's checkout (`cigen::tree`), so it never picks Go's version.
#[test]
fn an_ignored_version_file_never_picks_the_version() {
    let repo = files("");
    repo.write(".gitignore", ".go-version\n")
        .write(".go-version", "1.24.1\n")
        .generate();
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    assert!(workflow.contains("'go.mod'"), "{workflow}");
    assert!(!workflow.contains(".go-version'"), "{workflow}");
}
