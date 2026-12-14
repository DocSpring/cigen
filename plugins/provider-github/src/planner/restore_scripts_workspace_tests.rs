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

/// Commits a submodule (a gitlink) at `path` in the scratch repository.
fn gitlink(scratch: &Scratch, path: &str) {
    let git = |args: &[&str]| {
        let status = cigen::git::command(&scratch.repo())
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(scratch.repo())
            .status()
            .unwrap();
        assert!(status.success(), "{args:?}");
    };
    let sha = "0123456789abcdef0123456789abcdef01234567";
    git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("160000,{sha},{path}"),
    ]);
    git(&["commit", "-q", "-m", "submodule"]);
}

/// A submodule's files are another repository's: neither the pack nor the clean-up before
/// unpacking sees them, so an output that holds one, is one or is in one is refused.
#[test]
fn an_output_with_a_submodule_is_refused() {
    for output in ["public", "public/sub", "public/sub/dist"] {
        let scratch = Scratch::new();
        gitlink(&scratch, "public/sub");
        scratch.write("public/app.js", "app\n");
        scratch.write("public/sub/dist/compiled.js", "compiled\n");
        let result = scratch.pack(&format!("{output}\n"));
        assert!(!result.status.success(), "{output}: {result:?}");
        says(&result, &format!("hold a git submodule ({output})"));
        assert!(!scratch.packed().exists(), "{output}");
    }
}

/// A tracked symlink at or above an output in the dependent's checkout would let the tar write
/// outside it: refused before anything is cleared or unpacked.
#[test]
fn unpacking_through_a_symlink_is_refused() {
    for (link, output) in [("linked", "linked"), ("up", "up/dist")] {
        let scratch = Scratch::new();
        let outside = scratch.path("outside");
        std::fs::create_dir_all(outside.join("dist")).unwrap();
        std::os::unix::fs::symlink("../outside", scratch.repo().join(link)).unwrap();
        let source = scratch.path("source");
        std::fs::create_dir_all(source.join(output)).unwrap();
        std::fs::write(source.join(output).join("app.js"), "app\n").unwrap();
        let tar = scratch.path("temp/cigen-outputs/build.tar");
        std::fs::create_dir_all(tar.parent().unwrap()).unwrap();
        let status = Command::new("tar")
            .arg("-cf")
            .arg(&tar)
            .arg(output)
            .current_dir(&source)
            .status()
            .unwrap();
        assert!(status.success());
        super::seal(&tar);
        let result = scratch.bash(
            super::super::unpack(),
            &[
                ("CIGEN_JOB", "test"),
                ("CIGEN_PRODUCER", "build"),
                ("CIGEN_OUTPUTS", &format!("{output}\n")),
                ("CIGEN_SKIPPED", ""),
                ("CIGEN_HASH", "h1"),
                ("CIGEN_KEY", ""),
                ("CIGEN_RESTORED", ""),
            ],
        );
        assert!(!result.status.success(), "{output}: {result:?}");
        says(&result, &format!("has a symlink at or above {output}"));
        assert!(!outside.join("app.js").exists() && !outside.join("dist/app.js").exists());
    }
}

/// Nested outputs pack each file once.
#[test]
fn nested_outputs_pack_each_file_once() {
    let scratch = Scratch::new();
    scratch.write("public/a/y", "y\n");
    let output = scratch.pack("public\npublic/a\n");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(listing(&scratch.packed()), ["public/a/y"]);
}
