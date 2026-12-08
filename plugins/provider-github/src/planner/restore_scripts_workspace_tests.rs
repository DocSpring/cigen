//! What a workspace already holds: a runner that keeps it between jobs (`clean: false`), and
//! a git repository a producer's steps left inside an output.
use super::*;

/// An untracked copy of an output from an earlier job never beats the tar's, whether the
/// producer ran in this run or the plan restored its pass, and a file the tar doesn't hold is
/// gone; a tracked file, from this job's checkout, still wins.
#[test]
fn an_earlier_jobs_copy_of_an_output_is_replaced() {
    for (skipped, tar) in [
        (false, "temp/cigen-outputs/build.tar"),
        (true, "home/.cache/cigen/outputs/build.tar"),
    ] {
        let scratch = Scratch::new();
        scratch.write("public/robots.txt", "robots v2\n");
        scratch.write("public/app.js", "STALE\n");
        scratch.write("public/old.js", "from another hash\n");
        old_tar(&scratch, tar);
        let output = unpack(&scratch, skipped, "cigen/1/0/build/h1/1-1");
        assert!(output.status.success(), "{output:?}");
        assert_eq!(scratch.read("public/app.js"), "app\n", "skipped: {skipped}");
        assert!(!scratch.repo().join("public/old.js").exists());
        assert_eq!(scratch.read("public/robots.txt"), "robots v2\n");
    }
}

/// An output that can't be cleared (here, outside any git repository) fails, unpacking
/// nothing over the earlier copy.
#[test]
fn an_output_that_cant_be_cleared_fails() {
    let scratch = Scratch::new();
    std::fs::remove_dir_all(scratch.repo().join(".git")).unwrap();
    scratch.write("public/app.js", "STALE\n");
    old_tar(&scratch, "temp/cigen-outputs/build.tar");
    let output = unpack(&scratch, false, "");
    assert!(!output.status.success(), "{output:?}");
    says(
        &output,
        "couldn't delete the files git doesn't track under public",
    );
    assert_eq!(scratch.read("public/app.js"), "STALE\n");
}

/// A git repository the steps made inside an output would be packed whole, its `.git` and any
/// link in it included: refused.
#[test]
fn a_git_repository_inside_an_output_is_refused() {
    let scratch = Scratch::new();
    scratch.write("public/app.js", "app\n");
    scratch.write("public/nested/file", "x\n");
    let status = cigen::git::command(&scratch.repo().join("public/nested"))
        .args(["init", "-q", "."])
        .current_dir(scratch.repo().join("public/nested"))
        .status()
        .unwrap();
    assert!(status.success());
    let output = scratch.pack("public\n");
    assert!(!output.status.success(), "{output:?}");
    says(
        &output,
        "hold a git repository of their own (public/nested/)",
    );
    assert!(!scratch.packed().exists());
}

/// A path git would read as pathspec magic is taken literally.
#[test]
fn an_output_is_never_a_pathspec() {
    let scratch = Scratch::new();
    scratch.write("public/app.js", "app\n");
    let output = scratch.pack(":/public\n");
    assert!(!output.status.success(), "{output:?}");
    says(&output, "lists :/public in artifacts:");
}
