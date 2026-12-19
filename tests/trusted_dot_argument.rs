//! #925: in a trusted step, a `.` that is another command's argument (a build context) is no `.`
//! command, even beside a quoted word holding a variable: the job doesn't hash every file. A `.`
//! in command position, in a command substitution included, still sources a script.

mod support;

use support::fixture_repo::FixtureRepo;

/// `cigen explain test` for a job whose one trusted step runs `script`.
fn explained(script: &str) -> String {
    let indented: String = script
        .lines()
        .map(|line| format!("            {line}\n"))
        .collect();
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        \
             inputs: ['src/**']\n        steps:\n          - name: Build\n            \
             trust_inputs: builds and smoke-tests the image\n            run: |\n  {}",
            indented.replace('\n', "\n  ").trim_end_matches(' ')
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("Dockerfile", "FROM scratch\n")
    .write("env.sh", "export V=1\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(output.status.success(), "{script}: {output:?}");
    text
}

const SOURCES: &str = "sources a script or runs `eval`";

#[test]
fn a_build_context_before_a_quoted_variable_sources_nothing() {
    for script in [
        "docker build -t \"a:${H}\" .\ndocker run \"a:${H}\"",
        "docker build -t \"a:$(git rev-parse HEAD)\" .\ndocker run \"a:${H}\"",
        "docker build -t 'a:${H}' . && docker run \"a:${H}\"",
    ] {
        let said = explained(script);
        assert!(!said.contains(SOURCES), "{script}\n{said}");
    }
}

#[test]
fn a_dot_command_still_sources() {
    for script in [
        "docker build -t \"a:${H}\" .\n. ./env.sh",
        "echo \"$(. ./env.sh; echo x)\"",
        "X=\"${A:-$(source ./env.sh)}\"",
    ] {
        let said = explained(script);
        assert!(said.contains(SOURCES), "{script}\n{said}");
    }
}
