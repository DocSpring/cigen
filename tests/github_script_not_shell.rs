//! `actions/github-script`'s `script` is JavaScript the action's Node runtime runs, never shell
//! (#666): an apostrophe in a comment or a string doesn't refuse the step. A script that names
//! a project file (`require('./x.js')`, `fs.readFileSync`) still does.

mod support;

use support::fixture_repo::FixtureRepo;

/// `cigen validate` for a job whose first step uses `actions/github-script` with `script`.
fn validate(script: &str) -> std::process::Output {
    let indented: String = script
        .lines()
        .map(|line| format!("          {line}\n"))
        .collect();
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n  - uses: actions/github-script@v7\n    \
                 with:\n      script: |\n{indented}  - name: Run tests\n    run: echo testing\n"
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("x.js", "module.exports = 1\n");
    repo.commit("initial");
    (support::cigen().current_dir(repo.path()))
        .args(["validate"])
        .output()
        .unwrap()
}

#[test]
fn an_apostrophe_in_a_script_is_read() {
    for script in [
        "// Don't comment twice.\ngithub.rest.issues.createComment({ ...context.repo, issue_number: 1, body: 'hi' })",
        "const note = \"it's done\";\ncore.info(note);",
        "core.setOutput('n', `${context.runNumber}`)",
    ] {
        let output = validate(script);
        assert!(output.status.success(), "{script}: {output:?}");
    }
}

#[test]
fn a_script_that_names_a_project_file_is_refused() {
    for script in [
        "const x = require('./x.js');\ncore.info(x);",
        "const fs = require('fs');\ncore.info(fs.readFileSync('x.js', 'utf8'));",
        "const { a } = await import('./x.js');",
    ] {
        let output = validate(script);
        assert!(!output.status.success(), "{script}: {output:?}");
    }
}
