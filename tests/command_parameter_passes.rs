//! A command's parameters are put in by one pass over the step's text, from left to right: the
//! GitHub provider's when it generates the step, CircleCI's when it processes the config. The
//! skip reader reads the step by calling that same pass (`cigen::templates::fill`), so a value
//! that makes something look like a template, or ends in a backslash, reads as the text that runs
//! (#354's review: probes b23, b25, b26, b27). The hidden script is written `tools/ch*.sh`, a
//! glob: the reader refuses it, so the job always runs, but only if the reader reads the text
//! that runs. A literal path would be hashed however the text was filled, and prove nothing.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};
use support::working_directory::always_runs_warning;

/// A repository whose job `test` has `calls` (YAML list items) of the command `deps`, defined by
/// `command`, and the script `tools/check.sh`, which no input pattern names.
fn repo(calls: &str, command: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
             image: rust:latest\n        inputs: ['src/**']\n        steps:\n{calls}"
        ),
    )
    .write(".cigen/commands/deps.yml", command)
    .write("tools/check.sh", "echo checking\n")
    .write("tools/other.sh", "echo other\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate_unless_refused();
    repo
}

/// Either cigen refuses the step or always runs the job, or the job runs on its first push,
/// skips on the same commit, and runs again after `tools/check.sh` changes.
fn editing_the_hidden_script_reruns(repo: &FixtureRepo) {
    if let Some(warning) = always_runs_warning(repo) {
        eprintln!("always runs: {warning}");
        return;
    }
    let mut sim = simulator(repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    repo.write("tools/check.sh", "echo checking harder\n");
    let changed = repo.commit("change the script");
    assert!(
        tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()),
        "tools/check.sh changed and the job skipped (warning: {:?})",
        always_runs_warning(repo)
    );
}

/// The generated text of the step `Run tests`, with any refused step set aside. The config is
/// put back after, so the checks that follow see the step refused.
fn generated(repo: &FixtureRepo) -> String {
    let config = repo.path().join(".cigen/config.yml");
    let text = std::fs::read_to_string(&config).unwrap();
    repo.generate_set_aside();
    std::fs::write(&config, text).unwrap();
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    workflow
        .lines()
        .skip_while(|line| !line.contains("name: Run tests"))
        .take(6)
        .collect::<Vec<_>>()
        .join("\n")
}

/// b23: on GitHub, `\<< parameters.x >>` (CircleCI's escape) is filled like any template, here
/// inside single quotes with a value that closes them.
#[test]
fn an_escaped_template_in_single_quotes_is_filled_on_github() {
    let command = "parameters:\n  extra: { type: string, default: 'y' }\nsteps:\n  \
                   - name: Run tests\n    run: \"echo '\\\\<< parameters.extra >>'\"\n";
    let calls = "          - deps: { extra: \"a'; sh tools/ch*.sh; echo 'b\" }\n";
    let repo = repo(calls, command);
    assert!(
        generated(&repo).contains("sh tools/ch*.sh"),
        "{}",
        generated(&repo)
    );
    editing_the_hidden_script_reruns(&repo);
}

/// b25: the same escape with a plain value: `sh \tools/check.sh` runs the script.
#[test]
fn an_escaped_template_with_a_plain_value_runs_the_script() {
    let command = "parameters:\n  extra: { type: string, default: tools/other.sh }\nsteps:\n  \
                   - name: Run tests\n    run: \"sh \\\\<< parameters.extra >>\"\n";
    let calls = "          - deps: { extra: tools/check.sh }\n";
    let repo = repo(calls, command);
    assert!(
        generated(&repo).contains("sh \\tools/check.sh"),
        "{}",
        generated(&repo)
    );
    editing_the_hidden_script_reruns(&repo);
}

/// b26: a value `<` before `< parameters.extra >>` makes a here-doc whose end is
/// `parameters.extra`; the provider doesn't fill that again, so the script after it runs.
#[test]
fn a_template_a_value_builds_is_not_filled_again() {
    let command = "parameters:\n  a: { type: string, default: '<' }\n  \
                   extra: { type: string, default: 'x' }\nsteps:\n  - name: Run tests\n    \
                   run: |\n      cat << parameters.a >>< parameters.extra >> /dev/null\n      \
                   : '\n      parameters.extra\n      sh tools/ch*.sh #'\n";
    let repo = repo("          - deps\n", command);
    assert!(
        generated(&repo).contains("cat << parameters.extra >> /dev/null"),
        "{}",
        generated(&repo)
    );
    editing_the_hidden_script_reruns(&repo);
}

/// b27: a value ending in a backslash escapes nothing for the provider: the next template is
/// filled too.
#[test]
fn a_value_ending_in_a_backslash_escapes_nothing() {
    // `a` is always `x\`, so every text the reader makes has the backslash before the template.
    let command = "parameters:\n  a: { type: string, default: 'x\\' }\n  \
                   extra: { type: string, default: 'y' }\nsteps:\n  - name: Run tests\n    \
                   run: \"echo '<< parameters.a >><< parameters.extra >>'\"\n";
    let calls = "          - deps: { extra: \"a'; sh tools/ch*.sh; echo 'b\" }\n";
    let repo = repo(calls, command);
    assert!(
        generated(&repo).contains("echo 'x\\a'; sh tools/ch*.sh"),
        "{}",
        generated(&repo)
    );
    editing_the_hidden_script_reruns(&repo);
}

/// The script a parameter's default names is hashed: changing the default to another script is
/// another step, and the job runs.
#[test]
fn a_changed_default_reruns() {
    let command = |default: &str| {
        format!(
            "parameters:\n  extra: {{ type: string, default: {default} }}\nsteps:\n  \
             - name: Run tests\n    run: sh << parameters.extra >>\n"
        )
    };
    let repo = repo("          - deps\n", &command("tools/check.sh"));
    assert_eq!(always_runs_warning(&repo), None);
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    repo.write(".cigen/commands/deps.yml", &command("tools/other.sh"));
    repo.generate();
    let second = repo.commit("another default");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&second)).unwrap()));
    // And the new default's script is followed.
    repo.write("tools/other.sh", "echo other, changed\n");
    let third = repo.commit("change the new script");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&third)).unwrap()));
}

/// A command that forwards its own parameter to another (`deps: { extra: << parameters.o >> }`):
/// the inner value is a template whose value this text doesn't show, so the job always runs.
#[test]
fn a_forwarded_parameter_always_runs() {
    let command = "parameters:\n  extra: { type: string, default: '' }\nsteps:\n  \
                   - name: Run tests\n    run: sh << parameters.extra >>\n";
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
         - outer: { o: tools/check.sh }\n",
    )
    .write(".cigen/commands/deps.yml", command)
    .write(
        ".cigen/commands/outer.yml",
        "parameters:\n  o: { type: string }\nsteps:\n  - deps: { extra: '<< parameters.o >>' }\n",
    )
    .write("tools/check.sh", "echo checking\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate_unless_refused();
    assert!(
        generated(&repo).contains("sh tools/check.sh"),
        "{}",
        generated(&repo)
    );
    let warning = always_runs_warning(&repo).expect("the job always runs");
    assert!(warning.contains("parameters.extra"), "{warning}");
}

/// On CircleCI, the reader reads a command's text by CircleCI's rules: `\<<` is its escape, so
/// `cat \<< parameters.extra >>` reads a here-doc, not the script, and the job always runs.
#[test]
fn circleci_reads_its_own_escape() {
    let circleci = |run: &str| {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
             image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
             - deps: { extra: tools/check.sh }\n",
        )
        .write(
            ".cigen/commands/deps.yml",
            &format!(
                "parameters:\n  extra: {{ type: string, default: tools/check.sh }}\nsteps:\n  \
                 - run: {run}\n"
            ),
        )
        .write("tools/check.sh", "echo checking\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate_unless_refused();
        always_runs_warning(&repo)
    };
    let escaped = circleci("\"cat \\\\<< parameters.extra >>\"").expect("a here-doc always runs");
    assert!(escaped.contains("here-doc"), "{escaped}");
    assert_eq!(circleci("sh << parameters.extra >>"), None);
}

/// On CircleCI, a value that builds a tag (`<` before `< parameters.extra >>`) makes a text CircleCI
/// may read again, which nothing proves it doesn't: the job always runs.
#[test]
fn circleci_text_holding_a_tag_after_the_fill_always_runs() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: rust:latest\n        inputs: ['src/**']\n        steps:\n          - deps\n",
    )
    .write(
        ".cigen/commands/deps.yml",
        "parameters:\n  a: { type: string, default: '<' }\n  \
         extra: { type: string, default: tools/check.sh }\nsteps:\n  \
         - run: \"echo '<< parameters.a >>< parameters.extra >>'\"\n",
    )
    .write("tools/check.sh", "echo checking\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate_unless_refused();
    let warning = always_runs_warning(&repo).expect("the job always runs");
    assert!(warning.contains("parameters.extra"), "{warning}");
}
