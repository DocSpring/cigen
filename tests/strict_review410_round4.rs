//! #410's fourth review: a temporary directory named inside an option word is carried as one
//! named alone is (`--target-directory=/tmp/d`, `-rt/tmp/d`, `-C/tmp/u`); an extraction that
//! keeps absolute or `..` member names writes outside the project wherever it points; and a
//! script run from a temporary directory is refused in any step, since an earlier step, a cache
//! or an artifact may have filled it from project files cigen can't name.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::{always_runs_warning, block_step, fixture_in};

fn config(steps: &[&str]) -> String {
    let steps: String = steps.iter().map(|step| block_step(step)).collect();
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n{steps}"
    )
}

/// The job's hash with `tools/payload/x` and `tools/run_me.sh` holding `script`.
fn hash(steps: &[&str], script: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config(steps))
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/payload/x", script)
        .write("tools/run_me.sh", script)
        .write("tools/abs.tar", "not read\n")
        .write("tools/rel.zip", "not read\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Editing the file the steps end up running moves the job's hash.
fn editing_moves_the_hash(steps: &[&str]) {
    assert_ne!(
        hash(steps, "echo one\n"),
        hash(steps, "echo two\n"),
        "{steps:?}: editing the script must move the hash"
    );
}

fn read(step: &str) {
    let repo = fixture_in("", "", "", &block_step(step), "tools/check.sh");
    assert_eq!(always_runs_warning(&repo), None, "{step}");
}

#[test]
fn a_temporary_directory_inside_an_option_word_is_carried() {
    for (write, then) in [
        (
            "cp -r --target-directory=/tmp/d tools/payload",
            "sh /tmp/d/payload/x",
        ),
        ("cp -rt/tmp/d tools/payload", "sh /tmp/d/payload/x"),
        (
            "cp -r --target-dir=/tmp/d tools/payload",
            "sh /tmp/d/payload/x",
        ),
        ("cp -r -t /tmp/d tools/payload", "sh /tmp/d/payload/x"),
        (
            "tar -czf /tmp/p.tgz tools/payload\ntar -xzf /tmp/p.tgz -C/tmp/u --strip-components=2",
            "sh /tmp/u/x",
        ),
        (
            "tar -czf /tmp/p.tgz tools/payload\ntar -xzf /tmp/p.tgz -C /tmp/u --strip-components=2",
            "sh /tmp/u/x",
        ),
        // Run other than by a shell: the copied directory's name is carried.
        (
            "cp -r --target-directory=/tmp/d tools/payload",
            "cd /tmp/d/payload && make",
        ),
        (
            "cp -rt/tmp/d tools/payload",
            "BASH_ENV=/tmp/d/payload/x bash -c true",
        ),
    ] {
        editing_moves_the_hash(&[write, then]);
        let repo = fixture_in(
            "",
            "",
            "",
            &(block_step(write) + &block_step(then)),
            "tools/check.sh",
        );
        assert!(always_runs_warning(&repo).is_some(), "{write} then {then}");
    }
}

#[test]
fn an_extraction_that_keeps_member_paths_is_refused_wherever_it_points() {
    for step in [
        "tar -xPf tools/abs.tar -C /tmp/u",
        "tar --absolute-names -xf tools/abs.tar -C /tmp/u",
        "tar --abs -xf tools/abs.tar -C /tmp/u",
        "tar xPf tools/abs.tar -C /tmp/u",
        "bsdtar -xPf tools/abs.tar -C /tmp/u",
        "bsdtar --insecure -xf tools/abs.tar -C /tmp/u",
        "unzip -: -o tools/rel.zip -d /tmp/u",
        "7z x -spf tools/rel.zip -o/tmp/u",
    ] {
        editing_moves_the_hash(&[step, "sudo apt-get update", "sh tools/run_me.sh"]);
        let repo = fixture_in("", "", "", &block_step(step), "tools/check.sh");
        let warning = always_runs_warning(&repo).expect(step);
        assert!(
            warning.contains("a write outside the project"),
            "{step}: {warning}"
        );
    }
}

#[test]
fn a_script_run_from_a_temporary_directory_is_refused() {
    for step in [
        "sh /tmp/d/x",
        "bash \"$RUNNER_TEMP/d/x\"",
        "sudo python3 /tmp/d/x.py",
        "bash --rcfile=/tmp/d/rc -i",
        ". /tmp/d/env.sh",
        "/tmp/d/x",
        "\"$TMPDIR/d/x\"",
        "sh /var/tmp/x",
    ] {
        let repo = fixture_in("", "", "", &block_step(step), "tools/check.sh");
        let warning = always_runs_warning(&repo).expect(step);
        // A path built from a variable, and any sourced script, is refused for that first.
        assert!(
            step.contains('$')
                || step.starts_with(". ")
                || warning.contains("a script run from a temporary directory"),
            "{step}: {warning}"
        );
    }
}

#[test]
fn ordinary_temporary_writes_and_extractions_are_still_read() {
    for step in [
        "tar -xzf tools/p.tgz -C /tmp/u",
        "tar -xzf tools/p.tgz -C/tmp/u",
        "cp -r --target-directory=/tmp/d tools/payload",
        "python -m pytest --junitxml=/tmp/j.xml",
        "sh tools/check.sh > /tmp/out.log",
        "unzip -o tools/p.zip -d /tmp/u",
    ] {
        read(step);
    }
}
