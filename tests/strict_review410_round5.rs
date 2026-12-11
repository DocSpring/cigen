//! #410's fifth review: only an option cigen knows names a directory counts as a copy's or an
//! extraction's target, so an anchored `--exclude=/node_modules` or `-C./build` no longer makes
//! a job always run; GNU tar's `-s` takes no value, so `tar -xsPf` keeps its `-P`; and after a
//! cache or an artifact is restored into a temporary directory, any later word naming a path
//! under it, however spelled, makes the job always run.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::block_step;

/// A step restoring a cache into `path`.
fn restore(action: &str, path: &str) -> String {
    format!(
        "          - uses: {action}\n            with:\n              path: {path}\n              key: k\n"
    )
}

fn config(steps: &[String]) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n{}",
        steps.concat()
    )
}

fn runs(steps: &[&str]) -> Vec<String> {
    steps.iter().map(|step| block_step(step)).collect()
}

/// A repository with the job's `steps`, and `tools/run_me.sh` holding `script`.
fn repo(steps: &[String], script: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config(steps))
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/run_me.sh", script)
        .write("tools/abs.tar", "not read\n")
        .write("out.tar", "not read\n")
        .write("a", "a\n")
        .write("b", "b\n");
    repo.commit("initial");
    repo
}

/// `validate`'s `job_never_skips` warning for the job, if any.
fn never_skips(steps: &[String]) -> Option<String> {
    let repo = repo(steps, "echo one\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|warning| warning["code"] == "job_never_skips")
        .map(|warning| warning["message"].as_str().unwrap().to_string())
}

fn hash(steps: &[String], script: &str) -> String {
    let repo = repo(steps, script);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The job can skip, and editing the script its last step runs moves its hash.
fn skippable(steps: &[String]) {
    assert_eq!(never_skips(steps), None, "{steps:?}");
    assert_ne!(
        hash(steps, "echo one\n"),
        hash(steps, "echo two\n"),
        "{steps:?}: editing the script must move the hash"
    );
}

#[test]
fn an_option_value_that_names_no_target_leaves_the_job_skipping() {
    for write in [
        "rsync -a --exclude=/node_modules ./ dist/",
        "rsync -a --exclude=/.git ./ /tmp/o/",
        "rsync -a --exclude /node_modules ./ dist/",
        "tar -C./build -xf out.tar",
        "cp -t./dist a b",
        "cp --suffix=/x a b",
        "bsdtar -xf out.tar -s /old/new/",
        "bsdtar -xf out.tar -s/old/new/",
    ] {
        // The write comes last: a copy or extraction before a later step is a write cigen can't
        // list there (#500), so this checks only that its option value names no target outside
        // the project, which would be refused in its own step.
        skippable(&runs(&["sh tools/run_me.sh", write]));
    }
}

#[test]
fn a_directory_option_still_counts_as_the_target() {
    // Each copies a project file into a temporary directory; running the copy is refused.
    for (write, then) in [
        (
            "cp -t./dist tools/run_me.sh\ncp -t/tmp/d tools/run_me.sh",
            "sh /tmp/d/run_me.sh",
        ),
        (
            "rsync -a --temp-dir=/tmp/r tools/ /tmp/d/",
            "sh /tmp/d/run_me.sh",
        ),
        (
            "tar -cf /tmp/p.tar tools\ntar -C/tmp/u -xf /tmp/p.tar",
            "nohup /tmp/u/tools/run_me.sh",
        ),
        (
            "tar -cf /tmp/p.tar tools\nbsdtar -s /x/y/ -C /tmp/u -xf /tmp/p.tar",
            "nohup /tmp/u/tools/run_me.sh",
        ),
    ] {
        assert!(
            never_skips(&runs(&[write, then])).is_some(),
            "{write} then {then} was read"
        );
    }
}

#[test]
fn the_shortest_abbreviation_of_target_directory_counts() {
    // #410's sixth review: GNU's tools take `--t=` for `--target-directory`.
    for write in [
        "cp -r --t=/tmp/d tools",
        "mv --t=/tmp/d tools",
        "ln -s --t=/tmp/d tools",
        "install --t=/tmp/d tools/run_me.sh",
        "cp -r --t /tmp/d tools",
    ] {
        for then in ["nohup /tmp/d/tools/run_me.sh", "nohup /tmp/d/run_me.sh"] {
            assert!(
                never_skips(&runs(&[write, then])).is_some(),
                "{write} then {then} was read"
            );
        }
    }
}

#[test]
fn gnu_tar_s_takes_no_value_so_p_after_it_counts() {
    for extract in [
        "tar -xsPf tools/abs.tar -C /tmp/u",
        "tar xsPf tools/abs.tar",
        "gtar -xsPf tools/abs.tar",
    ] {
        let warning = never_skips(&runs(&[extract, "sudo apt-get update"]));
        assert!(warning.is_some(), "{extract} was read");
    }
}

#[test]
fn a_path_under_a_restored_temporary_directory_makes_the_job_always_run() {
    for (action, path) in [
        ("actions/cache@v4", "/tmp/d"),
        ("actions/cache/restore@v4", "/tmp/d"),
        ("actions/download-artifact@v4", "/tmp/d"),
        (
            "actions/cache@v4",
            "|\n                /tmp/d/*.sh\n                !/tmp/d/skip",
        ),
    ] {
        for run in [
            "sh /tmp/d/x",
            "sudo /tmp/d/x",
            "nohup /tmp/d/x",
            "timeout 60 /tmp/d/x",
            "env /tmp/d/x",
            "nice /tmp/d/x",
            "bash -o pipefail /tmp/d/x",
            "python3 -W ignore /tmp/d/x",
            "perl -I lib /tmp/d/x",
            "deno run /tmp/d/x",
            "make -f /tmp/d/x",
            "java -jar /tmp/d/x",
            "sh //tmp/d/x",
            "sh /./tmp/d/x",
            "sh /var/../tmp/d/x",
            "sh \"/tmp/d\"/x",
            "tar -C/tmp/d -cf out.tar .",
            "make --file=/tmp/d/x",
            "cat < /tmp/d/x",
        ] {
            let steps = [restore(action, path), block_step(run)];
            assert!(
                never_skips(&steps).is_some(),
                "{action} {path}, then {run} was read"
            );
        }
    }
}

#[test]
fn a_restored_directory_is_read_whatever_the_case_of_the_action_and_path() {
    // GitHub matches the action and its inputs in any case (#668).
    for action in [
        "actions/cache@v4",
        "Actions/Cache@v4",
        "actions/Cache/Restore@v4",
        "Actions/Download-Artifact@v4",
    ] {
        let restore = format!(
            "          - uses: {action}\n            with:\n              Path: ${{{{ runner.temp }}}}/d\n              Key: k\n"
        );
        let steps = [restore, block_step("nohup $RUNNER_TEMP/d/x")];
        assert!(
            never_skips(&steps).is_some(),
            "{action} with `Path` was read"
        );
    }
}

#[test]
fn a_restored_runner_temp_directory_is_matched_in_each_spelling() {
    for path in [
        "${{ runner.temp }}/d",
        "$RUNNER_TEMP/d",
        "${{runner.temp}}/d",
    ] {
        for run in [
            "nohup $RUNNER_TEMP/d/x",
            "nohup \"${RUNNER_TEMP}/d/x\"",
            "sh /home/runner/work/_temp/d/x",
        ] {
            let steps = [restore("actions/cache@v4", path), block_step(run)];
            assert!(never_skips(&steps).is_some(), "{path}, then {run} was read");
        }
    }
}

#[test]
fn a_restore_elsewhere_or_another_path_leaves_the_job_skipping() {
    for (path, run) in [
        // The project's own scripts, after a restore into a temporary directory.
        ("/tmp/d", "sh tools/run_me.sh"),
        // Another temporary directory whose name starts the same.
        ("/tmp/d", "echo /tmp/dd/x > /dev/null\nsh tools/run_me.sh"),
        // A cache outside a temporary directory: the package manager's own.
        ("~/.cache/pip", "sh tools/run_me.sh"),
    ] {
        skippable(&[restore("actions/cache@v4", path), block_step(run)]);
    }
}
