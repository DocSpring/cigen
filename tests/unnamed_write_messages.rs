//! #595: a step refused for a write an earlier step made that cigen can't name blames that
//! earlier step, quoting the write, and only commands after it: never one that runs before it,
//! in the job's own steps or a command's. Fixed in 0.5.0; these hold it.

mod support;

use support::fixture_repo::FixtureRepo;

fn generate(commands: &str, steps: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\n{commands}workflows:\n  ci:\n    jobs:\n      test:\n        \
             image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n{steps}"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    match repo.try_generate() {
        Ok(()) => String::new(),
        Err(error) => error,
    }
}

/// `make` runs before a directory copy to a name cigen can't see, and `make check` after it.
const STEPS: &str = "- run: make\n- name: Copy reports\n  run: cp -r tmp/reports tmp/flaky-${{ job.check_run_id }}\n- run: make check\n";

fn indent(text: &str, by: &str) -> String {
    text.lines().map(|line| format!("{by}{line}\n")).collect()
}

#[test]
fn only_commands_after_the_write_are_blamed() {
    let command = format!(
        "commands:\n  backend:\n    steps:\n{}",
        indent(STEPS, "      ")
    );
    for (commands, steps, writer, after) in [
        (
            String::new(),
            indent(STEPS, "          "),
            "step 1 `Copy reports`",
            "step 2 (`make check`)",
        ),
        (
            command,
            "          - backend\n".to_string(),
            "step 1 `Copy reports` of command `backend`",
            "step 2 (`make check`) of command `backend`",
        ),
    ] {
        let error = generate(&commands, &steps);
        for part in [
            writer,
            "it writes a file cigen can't name (`cp -r tmp/reports",
            after,
        ] {
            assert!(error.contains(part), "{part}\n{error}");
        }
        assert!(!error.contains("step 0"), "{error}");
    }
}

/// A trusted step in a command the job uses last doesn't refuse an action the job ran first.
#[test]
fn a_trusted_step_never_blames_an_earlier_action() {
    let commands = "commands:\n  report_failure:\n    steps:\n      - name: Generate failure report string\n        \
                    trust_inputs: only reads the logs\n        run: sh \"$REPORTER\"\n      \
                    - uses: actions/upload-artifact@v4\n        with: { name: report, path: report.txt }\n";
    let steps = "          - uses: actions/download-artifact@v4\n            with: { name: tarball }\n          \
                 - report_failure\n";
    let said = generate(commands, steps);
    assert!(!said.contains("download-artifact"), "{said}");
}
