//! What a step whose refusal is a note hashes (`trust_inputs`, or set aside with
//! `strict_inputs: false`): the grammar stopped reading it at the refusal, so the files it names
//! from where it runs (`$PWD/tools/m.sh`) and every file under a tracked directory it names
//! (`cp -r tools …`) are inputs. Each case was a false skip before `vouch:` hashed them (#518).

mod support;

use support::fixture_repo::FixtureRepo;

/// A line the grammar refuses: links written at names cigen can't see.
const LINKS: &str = "for dir in /opt/app/plugins/*/gems; do ln -s \"$dir\" \"plugins/$(basename \"$(dirname \"$dir\")\")/gems\"; done";

/// A `run:` step holding `lines`, with `extra` beside it.
fn step(lines: &[&str], extra: &str) -> String {
    let script: String = lines
        .iter()
        .map(|line| format!("              {line}\n"))
        .collect();
    format!("          - run: |\n{script}{extra}")
}

/// The config of job `test` running `steps`, with `job` lines in it.
fn config(job: &str, steps: &[String]) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n{job}        \
         inputs: ['src/**']\n        steps:\n{}",
        steps.concat()
    )
}

/// Each way a step's refusal becomes a note: trusted, or set aside.
fn notes(lines: &[&str]) -> [String; 2] {
    [
        config(
            "",
            &[step(lines, "            trust_inputs: runs the tool\n")],
        ),
        config("        strict_inputs: false\n", &[step(lines, "")]),
    ]
}

fn repo(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/m.sh", "#!/bin/sh\nexit 0\n");
    repo.commit("initial");
    repo
}

fn run(repo: &FixtureRepo, args: &[&str]) -> std::process::Output {
    support::cigen()
        .current_dir(repo.path())
        .args(args)
        .output()
        .unwrap()
}

fn hash(repo: &FixtureRepo) -> String {
    let output = run(repo, &["hash", "--job", "test"]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).to_string()
}

/// Asserts `config` loads with a job that may skip, and editing `file` moves its hash.
fn hash_moves(config: &str, file: &str) {
    let repo = repo(config);
    let output = run(&repo, &["validate", "--format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["valid"], true, "{report}");
    assert!(
        !report["warnings"].to_string().contains("job_never_skips"),
        "{report}"
    );
    let before = hash(&repo);
    repo.write(file, "#!/bin/sh\nexit 1\n");
    repo.commit("edit");
    assert_ne!(before, hash(&repo), "false skip: editing {file}: {config}");
}

#[test]
fn a_step_whose_refusal_is_a_note_names_files_from_where_it_runs() {
    for tail in [
        "sh \"$PWD/tools/m.sh\"",
        "sh \"${PWD}/tools/m.sh\"",
        "sh \"$(pwd)/tools/m.sh\"",
        "sh \"`pwd`/tools/m.sh\"",
        "make --file=$PWD/tools/m.sh",
    ] {
        for config in notes(&[LINKS, tail]) {
            hash_moves(&config, "tools/m.sh");
        }
    }
}

#[test]
fn a_directory_such_a_step_names_is_hashed() {
    for tail in [
        "cp -r tools /opt/tools",
        "cp -r tools/ /opt/tools",
        "cp -r \"$PWD/tools\" /opt/tools",
    ] {
        for config in notes(&[LINKS, tail]) {
            hash_moves(&config, "tools/m.sh");
        }
    }
}

#[test]
fn a_trusted_step_that_changes_directory_hashes_the_directory_it_names() {
    for config in notes(&["cd tools && eval \"sh m.sh\""]) {
        hash_moves(&config, "tools/m.sh");
    }
}

#[test]
fn trust_inputs_inside_a_step_is_an_error_and_never_reaches_the_workflow() {
    let errors = |config: &str| {
        let repo = repo(config);
        let output = run(&repo, &["validate", "--format", "json"]);
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["valid"], false, "{report}");
        assert!(!run(&repo, &["generate"]).status.success());
        report["errors"].to_string()
    };
    let with = "          - uses: some-org/run-action@0123456789abcdef0123456789abcdef01234567\n            with:\n              \
                trust_inputs: fine\n";
    assert!(errors(&config("", &[with.to_string()])).contains("inside `with`"));
    let env = "          - run: make\n            env:\n              trust_inputs: fine\n";
    assert!(errors(&config("", &[env.to_string()])).contains("inside `env`"));
}
