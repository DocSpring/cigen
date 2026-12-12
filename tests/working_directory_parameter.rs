//! A working directory that is a command's parameter (Immich's `setup_mise_in`, whose action
//! gets `working_directory: << parameters.dir >>`, called with `./mobile` and `./native`). Each
//! value the calls pass is placed, and the step is read from each, so the job skips; before, the
//! template itself was the directory, which cigen can't place, and the job never skipped.

mod support;

use support::fixture_repo::FixtureRepo;

/// A project whose job `test` calls the command `in_dir` once per `dirs` entry (as written in
/// YAML), and whose command's step is `step`; `a/check.sh` and `b/check.sh` exist.
fn project(step: &str, dirs: &[&str]) -> FixtureRepo {
    let calls: String = dirs
        .iter()
        .map(|dir| format!("          - in_dir: {{ dir: {dir} }}\n"))
        .collect();
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\ncommands:\n  in_dir:\n    parameters:\n      dir:\n        type: string\n    \
             steps:\n{step}workflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        \
             inputs: ['src/**']\n        steps:\n{calls}"
        ),
    )
    .write("a/check.sh", "echo a\n")
    .write("b/check.sh", "echo b\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("project");
    repo
}

fn cigen(repo: &FixtureRepo, args: &[&str]) -> String {
    let output = (support::cigen().current_dir(repo.path()))
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8_lossy(&output.stdout).to_string() + &String::from_utf8_lossy(&output.stderr)
}

const RUN_IN_DIR: &str =
    "      - working-directory: << parameters.dir >>\n        run: sh check.sh\n";

/// Each call's directory is placed, and a change to the script any call runs changes the hash.
#[test]
fn each_value_of_a_parameter_working_directory_is_placed() {
    for dirs in [&["a"][..], &["./a", "b"]] {
        let repo = project(RUN_IN_DIR, dirs);
        let explained = cigen(&repo, &["explain", "test"]);
        assert!(!explained.contains("never skips"), "{dirs:?}: {explained}");
        assert!(explained.contains("a/check.sh"), "{dirs:?}: {explained}");
        for (dir, script) in [("a", "a/check.sh"), ("b", "b/check.sh")] {
            let used = dirs
                .iter()
                .any(|written| written.trim_start_matches("./") == dir);
            let before = cigen(&repo, &["hash", "--job", "test"]);
            repo.write(script, "echo changed\n");
            repo.commit("change");
            let after = cigen(&repo, &["hash", "--job", "test"]);
            assert_eq!(before != after, used, "{dirs:?}: changing {script}");
        }
    }
}

/// An action's `working_directory` input, as Immich passes it to its mise action.
#[test]
fn an_action_working_directory_parameter_is_placed() {
    let step = "      - uses: owner/setup@0123456789abcdef0123456789abcdef01234567\n        with:\n          \
                working_directory: << parameters.dir >>\n";
    let repo = project(step, &["./a", "./b"]);
    let explained = cigen(&repo, &["explain", "test"]);
    assert!(!explained.contains("never skips"), "{explained}");
}

/// A value cigen can't place (an expression, a directory outside the project) still makes the
/// job run.
#[test]
fn a_value_cigen_cant_place_still_runs_the_job() {
    for dirs in [
        &["a", "'${{ github.workspace }}/../x'"][..],
        &["'../outside'"],
    ] {
        let repo = project(RUN_IN_DIR, dirs);
        let explained = cigen(&repo, &["explain", "test"]);
        assert!(explained.contains("never skips"), "{dirs:?}: {explained}");
    }
}
