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

/// Runs the two steps (`copy`, then `write`) on the fixture with `tools/sub/up -> ../..`
/// committed, and returns `cigen explain`'s text.
fn explained_with_checked_out_link(copy: &str, write: &str) -> String {
    let steps = format!(
        "{}{}",
        step(&format!("'{copy}'")),
        step(&format!("'{write}'"))
    );
    let repo = fixture("", "", &steps);
    std::os::unix::fs::symlink("../..", repo.path().join("tools/sub/up")).unwrap();
    repo.write("t.tar", "an archive\n")
        .write("t.zip", "an archive\n");
    repo.commit("a link up");
    explained(&repo)
}

/// #588: `git mv` moves a link as `mv` does, and macOS's `ditto` copies one as `cp -a` does.
#[test]
fn a_link_moved_by_git_or_copied_by_ditto_always_runs() {
    for (copy, write) in [
        ("git mv tools/sub/up up4", "echo hi > up4/x.log"),
        ("git mv tools/sub x", "echo hi > x/up/q.log"),
        ("git -C tools mv sub/up up4", "echo hi > tools/up4/x.log"),
        ("ditto tools/sub/up up4", "echo hi > up4/x.log"),
        ("ditto tools/sub x", "echo hi > x/up/q.log"),
        ("ditto -V tools/sub x", "echo hi > x/up/q.log"),
        ("ditto --keepParent tools/sub x", "echo hi > x/sub/up/q.log"),
        (
            "git -c user.name=x mv tools/sub/up up4",
            "echo hi > up4/x.log",
        ),
        (
            "git --git-dir=.git --work-tree=. mv tools/sub/up up4",
            "echo hi > up4/x.log",
        ),
    ] {
        let explained = explained_with_checked_out_link(copy, write);
        assert!(explained.contains(RUNS), "{copy}: {explained}");
    }
}

/// #588: an archive may hold links, and cigen can't see which, so a path under where one is
/// extracted may go through one.
#[test]
fn a_path_under_an_extracted_archive_always_runs() {
    for (extract, write) in [
        (
            "tar xf t.tar -C x --strip-components=2",
            "echo hi > x/up/q.log",
        ),
        ("tar -xzf t.tar --directory=x", "echo hi > x/up/q.log"),
        (
            "tar --extract --file t.tar --directory x",
            "echo hi > x/up/q.log",
        ),
        ("tar -x -f t.tar -Cx", "echo hi > x/up/q.log"),
        ("tar xf t.tar", "echo hi > a/up/q.log"),
        ("bsdtar -xf t.tar -C x", "echo hi > x/up/q.log"),
        ("unzip -q t.zip -d x", "echo hi > x/up/q.log"),
        ("unzip t.zip", "echo hi > a/up/q.log"),
        ("ditto -x -k t.zip x", "echo hi > x/up/q.log"),
        ("7z x t.zip -ox", "echo hi > x/up/q.log"),
        ("cd x && tar xf ../t.tar", "echo hi > x/up/q.log"),
        ("unrar x t.rar", "echo hi > a/up/q.log"),
        ("cpio -id < t.tar", "echo hi > a/up/q.log"),
    ] {
        let explained = explained_with_checked_out_link(extract, write);
        assert!(explained.contains(RUNS), "{extract}: {explained}");
    }
}

/// A path outside where an archive is extracted, or an archive only listed or made, adds no
/// link.
#[test]
fn a_path_beside_an_extracted_archive_is_read() {
    for (extract, read) in [
        ("tar xf t.tar -C x", "cat tools/sub/README.md"),
        ("tar xf t.tar -C /tmp/u", "echo hi > tools/sub/x.log"),
        ("unzip -o t.zip -d ~/u", "echo hi > tools/sub/x.log"),
        ("tar xf t.tar", "echo hi > /tmp/u/x.log"),
        ("unzip -o t.zip", "echo hi > ~/x.log"),
        ("tar tf t.tar", "cat tools/sub/README.md"),
        ("tar cf out.tar tools/check.sh", "cat tools/sub/README.md"),
        ("unzip -l t.zip", "cat tools/sub/README.md"),
        (
            "ditto -c -k tools/check.sh out.zip",
            "cat tools/sub/README.md",
        ),
    ] {
        let steps = format!(
            "{}{}",
            step(&format!("'{extract}'")),
            step(&format!("'{read}'"))
        );
        let explained = explained(&fixture("", "", &steps));
        assert!(
            !explained.contains("symbolic link"),
            "{extract}: {explained}"
        );
    }
}

/// #588's review: a path given as an option's value (`--output=up4/q.log`, `-oup4/q.log`) goes
/// through a made link as one given as its own word does.
#[test]
fn an_option_value_through_a_made_link_always_runs() {
    for (copy, write) in [
        ("tar xf t.tar", "sort --output=a/up/q.log tools/check.sh"),
        ("tar xf t.tar", "sort -oa/up/q.log tools/check.sh"),
        (
            "cp -P tools/sub/up up4",
            "sort --output=up4/q.log tools/check.sh",
        ),
        ("cp -P tools/sub/up up4", "sort -oup4/q.log tools/check.sh"),
    ] {
        let explained = explained_with_checked_out_link(copy, write);
        assert!(explained.contains(RUNS), "{copy}; {write}: {explained}");
    }
}

/// #588's review: a folder written in quotes is the folder, and one cigen can't place is
/// anywhere.
#[test]
fn a_quoted_or_unplaceable_folder_always_runs() {
    for (extract, write) in [
        ("7z x t.zip -o\"out\"", "echo hi > out/up/q.log"),
        ("tar xf t.tar --directory=\"out\"", "echo hi > out/up/q.log"),
        ("tar xf t.tar -C \"$OUT\"", "echo hi > out/up/q.log"),
        ("python3 -m tarfile -e t.tar", "echo hi > a/up/q.log"),
        ("patch -p1 -i t.zip", "echo hi > a/up/q.log"),
        ("cp -P tools/sub/up \"$X\"", "echo hi > a/up/q.log"),
        ("cp -a tools/sub \"$X\"", "echo hi > a/up/q.log"),
        ("cd tools && cp -P sub/up \"$X\"", "echo hi > a/up/q.log"),
    ] {
        let explained = explained_with_checked_out_link(extract, write);
        assert!(explained.contains(RUNS), "{extract}: {explained}");
    }
}

/// A trusted copy of a link may still leave one, at a place cigen can name or anywhere:
/// `trust_inputs` sets aside the write, not a link the copy carries (#580).
#[test]
fn a_trusted_copy_of_a_link_to_an_unnamed_place_always_runs() {
    for (copy, write) in [
        ("cp -P tools/sub/up up4", "echo hi > up4/q.log"),
        (
            "cp -a tools/sub \"x-${{ job.check_run_id }}\"",
            "echo hi > a/up/q.log",
        ),
        (
            "cp -P tools/sub/up \"x-${{ job.check_run_id }}\"",
            "echo hi > a/up/q.log",
        ),
    ] {
        let steps = format!(
            "{}            trust_inputs: covered by the inputs\n{}",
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

/// #999: a trusted step cigen can't read may still copy or make a link, at a place it can't
/// tell, so a later path with a folder in it counts. An archive extracted there is what the
/// trust vouches for, as one in a step cigen reads is.
#[test]
fn a_trusted_step_cigen_cant_read_may_leave_a_link_anywhere() {
    let trusted = |run: &str, write: &str| {
        let steps = format!(
            "{}            trust_inputs: covered by the inputs\n{}",
            step(&format!("'{run}'")),
            step(&format!("'{write}'"))
        );
        let repo = fixture("", "", &steps);
        std::os::unix::fs::symlink("../..", repo.path().join("tools/sub/up")).unwrap();
        repo.write("t.tar", "an archive\n");
        repo.commit("a link up");
        explained(&repo)
    };
    for run in [
        "cp -P tools/sub/up \"$X\"",
        "ln -s ../.. \"$X\"",
        "rsync -a tools/sub/ \"$X\"",
        "mv tools/sub \"$X\"",
    ] {
        let explained = trusted(run, "echo hi > a/up/q.log");
        assert!(explained.contains(RUNS), "{run}: {explained}");
    }
    let explained = trusted("tar xf \"$X\"", "echo hi > a/up/q.log");
    assert!(!explained.contains("symbolic link"), "{explained}");
}

/// #999: with no link in the checkout and none the job made, a trusted copy cigen can't read
/// has none to copy; a link it makes still counts.
#[test]
fn a_trusted_copy_with_no_link_to_copy_adds_none() {
    let trusted = |run: &str| {
        let steps = format!(
            "{}            trust_inputs: covered by the inputs\n{}",
            step(&format!("'{run}'")),
            step("'echo hi > a/up/q.log'")
        );
        explained(&fixture("", "", &steps))
    };
    let explained = trusted("cp tools/check.sh \"$X\"");
    assert!(!explained.contains("symbolic link"), "{explained}");
    let explained = trusted("ln -s ../.. \"$X\"");
    assert!(explained.contains(RUNS), "{explained}");
}

/// #999: a link a trusted step cigen can't read makes under a literal folder (`plugins/$(…)/gems`)
/// counts there, and a path elsewhere still reads. One whose step changes directory, or whose
/// destination starts with nothing literal, is anywhere.
#[test]
fn a_trusted_link_under_a_literal_folder_counts_there() {
    let trusted = |run: &str, then: &str| {
        let steps = format!(
            "{}            trust_inputs: covered by the inputs\n{}",
            step(&format!("'{run}'")),
            step(&format!("'{then}'"))
        );
        explained(&fixture("", "", &steps))
    };
    let run = "ln -s \"$D\" \"plugins/$(basename \"$D\")/gems\"";
    let explained = trusted(run, "echo hi > plugins/x/gems/q.log");
    assert!(explained.contains(RUNS), "{explained}");
    let explained = trusted(run, "sh tools/check.sh");
    assert!(!explained.contains(RUNS), "{explained}");
    for run in [
        "cd tools && ln -s \"$D\" \"plugins/$X\"",
        "ln -s \"$D\" \"$X/plugins\"",
        "ln -s \"$D\" \"plugins/../$X\"",
    ] {
        let explained = trusted(run, "sh tools/check.sh");
        assert!(explained.contains(RUNS), "{run}: {explained}");
    }
}

/// #999's review: `ln` with one operand links that operand's name in the step's directory; a
/// target folder in any spelling is where a copy lands; and `cp -s` makes links whether or not
/// one exists to copy, in a step cigen reads too.
#[test]
fn every_spelling_of_where_a_link_lands_counts() {
    let run = |steps: &[(&str, bool)], with_link: bool| {
        let steps: String = (steps.iter())
            .map(|(command, trusted)| {
                let trust = if *trusted {
                    "            trust_inputs: covered by the inputs\n"
                } else {
                    ""
                };
                format!("{}{trust}", step(&format!("'{command}'")))
            })
            .collect();
        let repo = fixture("", "", &steps);
        if with_link {
            std::os::unix::fs::symlink("../..", repo.path().join("tools/sub/up")).unwrap();
            repo.commit("a link up");
        }
        explained(&repo)
    };
    for (steps, with_link) in [
        (
            vec![("ln -s \"$D\"", true), ("echo hi > bin/x", false)],
            false,
        ),
        (
            vec![("ln -s /opt/tool/bin", true), ("echo hi > bin/x", false)],
            false,
        ),
        (
            vec![
                ("cp -a --target-directory=plugins tools/sub \"$X\"", true),
                ("echo hi > plugins/sub/up/q.log", false),
            ],
            true,
        ),
        (
            vec![
                ("cp -atplugins tools/sub \"$X\"", true),
                ("echo hi > plugins/sub/up/q.log", false),
            ],
            true,
        ),
        (
            vec![("cp -s \"$X\" h", true), ("echo hi > h/q.log", false)],
            false,
        ),
        (
            vec![("cp -rs \"$X\" h", true), ("echo hi > h/q.log", false)],
            false,
        ),
        (
            vec![("ln -s /etc/hosts h", false), ("echo x > h", false)],
            false,
        ),
        (
            vec![("cp -s /etc/hosts h", false), ("echo x > h", false)],
            false,
        ),
        (
            vec![("cp -s ../.. up4", false), ("echo hi > up4/x.log", false)],
            false,
        ),
    ] {
        let explained = run(&steps, with_link);
        assert!(explained.contains(RUNS), "{steps:?}: {explained}");
    }
    let explained = run(
        &[("ln -s /opt/tool/bin", true), ("sh tools/check.sh", false)],
        false,
    );
    assert!(!explained.contains(RUNS), "{explained}");
}

/// A trusted step cigen can't read that moves or copies into the home folder (`mv /tmp/t/x
/// "$HOME/.local/bin/"`) lands outside the project, so it leaves no link a later path goes
/// through. A destination that holds the project (the home folder itself, GitHub's `~/work`,
/// CircleCI's `working_directory`) may still put one there, and so may an archive extracted into
/// the project in a step cigen reads.
#[test]
fn a_trusted_copy_into_the_home_folder_leaves_no_project_link() {
    let trusted = |run: &str, then: &str| {
        let steps = format!(
            "{}            trust_inputs: covered by the inputs\n{}",
            step(&format!("'{run}'")),
            step(&format!("'{then}'"))
        );
        let repo = fixture("", "", &steps);
        std::os::unix::fs::symlink("../..", repo.path().join("tools/sub/up")).unwrap();
        repo.commit("a link up");
        explained(&repo)
    };
    for run in [
        "mv /tmp/t/tool \"$HOME/.local/bin/\"",
        "mv /tmp/t/tool \"${HOME}/.local/bin/\"",
        "cp -a /tmp/t/tool $HOME/.local/bin",
        "cp -a /tmp/t/tool ~/.local/bin/",
        "tar -xzf /tmp/t.tgz -C /tmp && mv /tmp/t/tool \"$HOME/.local/bin/\"",
    ] {
        let explained = trusted(run, "sh tools/check.sh");
        assert!(!explained.contains("symbolic link"), "{run}: {explained}");
    }
    for run in [
        "cp -a /tmp/t \"$HOME/\"",
        "cp -a /tmp/t \"$HOME\"",
        "cp -a /tmp/t ~",
        "cp -a /tmp/t \"$HOME/work/\"",
        "cp -a /tmp/t \"$HOME/$X/bin\"",
        "cp -a /tmp/t \"$HOME/.local/$X\"/..",
    ] {
        let explained = trusted(run, "sh tools/check.sh");
        assert!(explained.contains(RUNS), "{run}: {explained}");
    }
}

/// A self-hosted runner may hold its workspace under the home folder
/// (`~/actions-runner/_work/r/r`), so a trusted copy into any home folder may land in it.
#[test]
fn a_trusted_copy_into_home_on_a_self_hosted_runner_may_leave_a_link() {
    let steps = format!(
        "{}            trust_inputs: covered by the inputs\n{}",
        step("'mv /tmp/t/tool \"$HOME/.local/bin/\"'"),
        step("'sh tools/check.sh'")
    );
    let repo = fixture(
        "",
        "        github:\n          runs-on: [self-hosted, linux]\n",
        &steps,
    );
    std::os::unix::fs::symlink("../..", repo.path().join("tools/sub/up")).unwrap();
    repo.commit("a link up");
    let explained = explained(&repo);
    assert!(explained.contains(RUNS), "{explained}");
}

/// A CircleCI job (`keys` added to it) whose trusted first step runs `run`, then runs `then`,
/// with a link up two folders at `tools/sub/up`.
fn trusted_in(keys: &str, run: &str, then: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: cimg/base:current\n{keys}        \
             inputs: ['src/**']\n        steps:\n          - run: '{run}'\n            trust_inputs: covered by the inputs\n          \
             - run: '{then}'\n"
        ),
    )
    .write("tools/sub/check.sh", "echo checked\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    std::os::unix::fs::symlink("../..", repo.path().join("tools/sub/up")).unwrap();
    repo.commit("a link up");
    explained(&repo)
}

/// On CircleCI the project is under the home folder (`~/project`): a trusted copy into the home
/// folder itself may land in it, while one into another folder there doesn't.
#[test]
fn a_trusted_copy_into_circleci_home_counts_only_where_it_holds_the_project() {
    let trusted = |run: &str| trusted_in("", run, "sh tools/sub/check.sh");
    let explained = trusted("mv /tmp/t/tool \"$HOME/.local/bin/\"");
    assert!(!explained.contains("symbolic link"), "{explained}");
    for run in ["cp -a /tmp/t \"$HOME/\"", "cp -a /tmp/t ~"] {
        let explained = trusted(run);
        assert!(explained.contains(RUNS), "{run}: {explained}");
    }
    // Another working directory: a folder on the way to it holds it.
    let keys = "        circleci:\n          working_directory: ~/code/app\n";
    let explained = trusted_in(
        keys,
        "cp -a /tmp/t \"$HOME/code/\"",
        "sh tools/sub/check.sh",
    );
    assert!(explained.contains(RUNS), "{explained}");
    let explained = trusted_in(
        keys,
        "mv /tmp/t/tool \"$HOME/.local/bin/\"",
        "sh tools/sub/check.sh",
    );
    assert!(!explained.contains("symbolic link"), "{explained}");
    // A copy into the project, by its path from home, in a step cigen can't read, may carry a
    // link there.
    let run = "eval \"$SETUP\"; cp -a tools/sub \"$HOME/project/x\"";
    let explained = trusted_in("", run, "echo hi > x/up/q.log");
    assert!(explained.contains(RUNS), "{explained}");
}

/// An archive extracted into the project, in a step cigen reads, may hold a link; one extracted
/// into `/tmp` can't put one in the project.
#[test]
fn an_archive_extracted_into_the_project_may_hold_a_link() {
    let read = |run: &str| {
        let steps = format!(
            "{}{}",
            step(&format!("'{run}'")),
            step("'sh tools/sub/check.sh'")
        );
        let repo = fixture("", "", &steps);
        repo.write("t.tgz", "an archive\n");
        repo.commit("an archive");
        explained(&repo)
    };
    for run in ["tar -xzf t.tgz -C .", "tar -xzf t.tgz -C tools"] {
        let explained = read(run);
        assert!(explained.contains(RUNS), "{run}: {explained}");
    }
    let explained = read("tar -xzf t.tgz -C /tmp");
    assert!(!explained.contains("symbolic link"), "{explained}");
}

/// #1044: a copy, move, link or extraction into the project by a path that spells the
/// workspace (CircleCI's `~/project` in each spelling, GitHub's `$GITHUB_WORKSPACE`) lands in the
/// project, so a later path through what it carried is refused as through a link.
#[test]
fn a_destination_spelled_from_the_workspace_carries_links() {
    let circleci_job = |run: &str, trust: &str, then: &str| {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: cimg/base:current\n        \
                 inputs: ['src/**']\n        steps:\n          - run: '{run}'\n{trust}          - run: '{then}'\n"
            ),
        )
        .write("tools/sub/check.sh", "echo checked\n")
        .write("t.tar", "an archive\n")
        .write("src/lib.rs", "pub fn one() {}\n");
        std::os::unix::fs::symlink("../..", repo.path().join("tools/sub/up")).unwrap();
        repo.commit("a link up");
        explained(&repo)
    };
    let circleci = |run: &str, then: &str| circleci_job(run, "", then);
    for (run, then) in [
        ("cp -a tools/sub ~/project/x", "echo hi > x/up/q.log"),
        ("cp -a tools/sub $HOME/project/x", "echo hi > x/up/q.log"),
        (
            "cp -a tools/sub \"$HOME/project/x\"",
            "echo hi > x/up/q.log",
        ),
        ("cp -a tools/sub ${HOME}/project/x", "echo hi > x/up/q.log"),
        (
            "cp -a tools/sub /home/circleci/project/x",
            "echo hi > x/up/q.log",
        ),
        ("cp -a -t ~/project/x tools/sub", "echo hi > x/sub/up/q.log"),
        ("mv tools/sub ~/project/x", "echo hi > x/up/q.log"),
        ("ln -s ../.. ~/project/lnk", "echo hi > lnk/q.log"),
        ("tar -xf t.tar -C ~/project/out", "echo hi > out/a/q.log"),
    ] {
        let explained = circleci(run, then);
        assert!(explained.contains(RUNS), "{run}: {explained}");
    }
    // Under `trust_inputs` the step's refusals are notes, so only what it records stops a later
    // path: a link made by a home path is refused alone as a write outside the project.
    let trust = "            trust_inputs: covered by the inputs\n";
    for (run, then) in [
        ("ln -s ../.. ~/project/lnk", "echo hi > lnk/q.log"),
        ("cp -a tools/sub ~/project/x", "echo hi > x/up/q.log"),
    ] {
        let explained = circleci_job(run, trust, then);
        assert!(
            explained.contains("a symbolic link the job made"),
            "{run}: {explained}"
        );
    }
    // GitHub's workspace by its variable.
    for (run, then) in [
        (
            "cp -a tools/sub \"$GITHUB_WORKSPACE/x\"",
            "echo hi > x/up/q.log",
        ),
        ("ln -s ../.. $GITHUB_WORKSPACE/lnk", "echo hi > lnk/q.log"),
    ] {
        let steps = format!(
            "{}{}",
            step(&format!("'{run}'")),
            step(&format!("'{then}'"))
        );
        let repo = fixture("", "", &steps);
        std::os::unix::fs::symlink("../..", repo.path().join("tools/sub/up")).unwrap();
        repo.commit("a link up");
        let explained = explained(&repo);
        assert!(explained.contains(RUNS), "{run}: {explained}");
    }
}

/// A trusted step cigen can't read whose destination is under another user's home
/// (`~circleci/project` is CircleCI's project) or `~+` may put a link anywhere (#1044).
#[test]
fn a_trusted_destination_under_another_users_home_may_be_anywhere() {
    for (run, then) in [
        (
            "cp -a tools/sub ~circleci/project/x",
            "echo hi > x/up/q.log",
        ),
        (
            "cp -a tools/sub ~circleci/project/x",
            "echo hi > src/up/q.log",
        ),
        ("ln -s ../.. ~circleci/project/lnk", "echo hi > lnk/q.log"),
        ("cp -a tools/sub ~+/x", "echo hi > x/up/q.log"),
    ] {
        let explained = trusted_in("", run, then);
        assert!(
            explained.contains("a symbolic link the job made"),
            "{run}: {explained}"
        );
    }
}
