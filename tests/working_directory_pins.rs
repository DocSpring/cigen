//! Toolchain pins in the directory a step runs in (#701). mise, asdf and the setup actions read a
//! version file from the working directory upward, so a step in `mobile` installs what
//! `mobile/mise.toml` pins: changing it changes the job's hash, as the root's pins do. Before,
//! only the root's pins counted, and Immich's mobile jobs (whose mise action gets
//! `working_directory: ./mobile`) would skip on a new pin.

mod support;

use support::fixture_repo::FixtureRepo;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

/// A project whose job `test` has `steps` (YAML under `steps:`), with `commands` beside it,
/// and a pin in `mobile`, `a`, `a/b` and `other`.
fn project(steps: &str, commands: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\n{commands}workflows:\n  ci:\n    jobs:\n      test:\n        \
             image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n{steps}"
        ),
    )
    .write("mobile/mise.toml", "[tools]\nflutter = '3.1'\n")
    .write("a/.tool-versions", "nodejs 22.1.0\n")
    .write("a/b/check.sh", "echo b\n")
    .write("other/mise.toml", "[tools]\npython = '3.12'\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("project");
    repo
}

fn hash(repo: &FixtureRepo) -> String {
    let output = (support::cigen().current_dir(repo.path()))
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).to_string()
}

/// Whether changing `pin` changes `test`'s hash.
fn moves(repo: &FixtureRepo, pin: &str) -> bool {
    let before = hash(repo);
    repo.write(pin, "# changed\n");
    repo.commit("change a pin");
    before != hash(repo)
}

#[test]
fn a_pin_in_a_steps_working_directory_counts() {
    let run = "          - working-directory: mobile\n            run: mise run test\n";
    let action = format!(
        "          - uses: jdx/mise-action@{SHA}\n            with:\n              working_directory: ./mobile\n"
    );
    for steps in [run, action.as_str()] {
        assert!(moves(&project(steps, ""), "mobile/mise.toml"), "{steps}");
        assert!(!moves(&project(steps, ""), "other/mise.toml"), "{steps}");
    }
}

/// Immich's form: a command's parameter names the directory, and a pin in a directory between
/// it and the root counts too.
#[test]
fn a_pin_above_a_parameter_working_directory_counts() {
    let commands = format!(
        "commands:\n  mise_in:\n    parameters:\n      dir:\n        type: string\n    steps:\n      \
         - uses: jdx/mise-action@{SHA}\n        with:\n          working_directory: << parameters.dir >>\n"
    );
    let steps = "          - mise_in: { dir: ./a/b }\n";
    assert!(moves(&project(steps, &commands), "a/.tool-versions"));
    assert!(!moves(&project(steps, &commands), "mobile/mise.toml"));
}

/// `explain` lists such a pin as a toolchain pin.
#[test]
fn explain_lists_a_steps_pin() {
    let repo = project(
        "          - working-directory: mobile\n            run: mise run test\n",
        "",
    );
    let output = (support::cigen().current_dir(repo.path()))
        .args(["explain", "test"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("mobile/mise.toml"), "{text}");
    assert!(!text.contains("other/mise.toml"), "{text}");
}

/// A tool a script runs after a `cd` reads that directory's pins: mise's shims, put on PATH by
/// its action at the root, run the version `mobile/mise.toml` pins (#708 review).
#[test]
fn a_pin_in_a_directory_a_script_cds_into_counts() {
    let steps = format!(
        "          - uses: jdx/mise-action@{SHA}\n          - run: cd mobile && mise run test\n"
    );
    assert!(moves(&project(&steps, ""), "mobile/mise.toml"));
    assert!(!moves(&project(&steps, ""), "other/mise.toml"));
}
