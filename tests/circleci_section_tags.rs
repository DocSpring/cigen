//! CircleCI's section tags in a command (#812): `<<# parameters.wait >>…<</ parameters.wait >>`
//! is the text inside when the call passes `wait: true`. cigen reads each job's step under the
//! value its call passes, so what the section's text names is an input of the jobs that turn it
//! on and of no other. Through `cigen hash` and `cigen validate`.

mod support;

use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;

/// A CircleCI config whose command `release` runs `ci/wait.sh` only when `wait` is true, and
/// `ci/no-wait.sh` only when it's false; job `on` calls it with `on_value`, job `off` with
/// `off_value`.
fn config(on_value: &str, off_value: &str) -> String {
    format!(
        "provider: circleci\n\
         commands:\n  release:\n    parameters:\n      wait: {{ type: boolean }}\n    steps:\n      \
         - run: echo release<<# parameters.wait >> && sh ci/wait.sh<</ parameters.wait >><<^ parameters.wait >> && sh ci/no-wait.sh<</ parameters.wait >>\n\
         workflows:\n  ci:\n    jobs:\n      \
         on:\n        image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          - release: {{ wait: {on_value} }}\n      \
         off:\n        image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          - release: {{ wait: {off_value} }}\n"
    )
}

fn repo(on_value: &str, off_value: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(on_value, off_value))
        .write("src/a.txt", "a\n")
        .write("ci/wait.sh", "echo wait\n")
        .write("ci/no-wait.sh", "echo no wait\n");
    repo.commit("initial");
    repo
}

fn hash(repo: &FixtureRepo, job: &str) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", job])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("warning"), "{stderr}");
    String::from_utf8(output.stdout).unwrap()
}

fn hashes(repo: &FixtureRepo) -> (String, String) {
    (hash(repo, "on"), hash(repo, "off"))
}

#[test]
fn a_section_s_text_is_an_input_only_of_the_jobs_that_turn_it_on() {
    let repo = repo("true", "false");
    let (on, off) = hashes(&repo);
    assert_ne!(on, off);
    assert_eq!(
        (on.clone(), off.clone()),
        hashes(&repo),
        "the hashes must be stable"
    );

    repo.write("ci/wait.sh", "echo wait longer\n");
    repo.commit("change the wait script");
    let (on_after, off_after) = hashes(&repo);
    assert_ne!(on, on_after, "the job with wait: true runs ci/wait.sh");
    assert_eq!(
        off, off_after,
        "the job with wait: false never runs ci/wait.sh"
    );

    repo.write("ci/no-wait.sh", "echo no wait at all\n");
    repo.commit("change the no-wait script");
    let (on_last, off_last) = hashes(&repo);
    assert_eq!(
        on_after, on_last,
        "an inverted section is off when wait is true"
    );
    assert_ne!(off_after, off_last, "and on when wait is false");
}

#[test]
fn flipping_one_call_s_value_reruns_that_job_alone() {
    let repo = repo("true", "false");
    let (on, off) = hashes(&repo);
    repo.write("cigen.yml", &config("true", "true"));
    repo.commit("wait in both");
    let (on_after, off_after) = hashes(&repo);
    assert_eq!(on, on_after);
    assert_ne!(off, off_after);
    // `off` now runs ci/wait.sh, so a change to it reruns both.
    repo.write("ci/wait.sh", "echo wait longer\n");
    repo.commit("change the wait script");
    let (on_last, off_last) = hashes(&repo);
    assert_ne!(on_after, on_last);
    assert_ne!(off_after, off_last);
}

#[test]
fn a_value_cigen_cant_see_reads_the_section_both_ways() {
    // A pipeline parameter is true or false; cigen can't tell which, so both scripts count.
    let repo = repo("true", "<< pipeline.parameters.wait >>");
    let off = hash(&repo, "off");
    repo.write("ci/wait.sh", "echo wait longer\n");
    repo.commit("change the wait script");
    let off_after = hash(&repo, "off");
    assert_ne!(off, off_after);
    repo.write("ci/no-wait.sh", "echo no wait at all\n");
    repo.commit("change the no-wait script");
    assert_ne!(off_after, hash(&repo, "off"));
}

#[test]
fn generate_passes_the_section_to_circleci_as_written() {
    let repo = repo("true", "false");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let generated = std::fs::read_to_string(repo.path().join(".circleci/config.yml")).unwrap();
    assert!(
        generated
            .contains("echo release<<# parameters.wait >> && sh ci/wait.sh<</ parameters.wait >>"),
        "{generated}"
    );
}

/// `validate`'s `invalid_section_tag` errors for `config`, as (path, message).
fn refusals(config: &str) -> Vec<(String, String)> {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config).write("src/a.txt", "a\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    report["errors"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|error| error["code"] == "invalid_section_tag")
        .map(|error| {
            let path: Vec<&str> = error["path"]
                .as_array()
                .unwrap()
                .iter()
                .map(|part| part.as_str().unwrap())
                .collect();
            (
                path.join("."),
                error["message"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

/// A config whose command `release` has `parameters` and the step `run`, called by job `on`
/// with `given`.
fn command(parameters: &str, run: &str, given: &str) -> String {
    format!(
        "provider: circleci\n\
         commands:\n  release:\n    parameters: {parameters}\n    steps:\n      - run: \"{run}\"\n\
         workflows:\n  ci:\n    jobs:\n      \
         on:\n        image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          - release: {given}\n"
    )
}

#[test]
fn a_section_cigen_cant_read_is_refused_with_its_step() {
    let boolean = "{ wait: { type: boolean, default: false } }";
    for (parameters, run, why) in [
        (boolean, "a<<# parameters.wait >> b", "never closed"),
        (boolean, "a<</ parameters.wait >>", "isn't open"),
        (
            "{ wait: { type: boolean, default: false }, more: { type: boolean, default: false } }",
            "<<# parameters.wait >><<# parameters.more >>x<</ parameters.more >><</ parameters.wait >>",
            "nested",
        ),
        (
            boolean,
            "<<# parameters.wait >>cat <<EOF<</ parameters.wait >>",
            "a `<<` that isn't a tag",
        ),
        // A malformed inverted tag is refused by name, never as a stray `<<`.
        (boolean, "a<<^ wait >>b", "isn't a section tag cigen reads"),
        (
            "{ wait: { type: string, default: x } }",
            "a<<# parameters.wait >> b<</ parameters.wait >>",
            "a string",
        ),
        (
            boolean,
            "a<<# parameters.other >> b<</ parameters.other >>",
            "doesn't declare",
        ),
    ] {
        let found = refusals(&command(parameters, run, "{}"));
        assert_eq!(found.len(), 1, "{run}: {found:?}");
        let (path, message) = &found[0];
        assert_eq!(path, "commands.release.steps.0", "{run}");
        assert!(message.contains("step 0 of command `release`"), "{message}");
        assert!(message.contains(why), "{run}: {message}");
    }
}

#[test]
fn a_call_must_pass_a_section_s_parameter_that_has_no_default() {
    let run = "a<<# parameters.wait >> b<</ parameters.wait >>";
    let found = refusals(&command("{ wait: { type: boolean } }", run, "{}"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "workflows.ci.jobs.on.steps.0");
    assert!(
        found[0]
            .1
            .contains("step 0 of job `on` calls `release` without `wait`"),
        "{}",
        found[0].1
    );
    assert!(
        refusals(&command(
            "{ wait: { type: boolean } }",
            run,
            "{ wait: true }"
        ))
        .is_empty()
    );
}

#[test]
fn a_job_s_own_step_holds_no_section() {
    let config = "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      on:\n        image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          - run: \"a<<# parameters.wait >> b<</ parameters.wait >>\"\n";
    let found = refusals(config);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].1.contains("a job has no parameters"),
        "{}",
        found[0].1
    );
}

#[test]
fn a_call_that_leaves_the_parameter_out_reads_its_default() {
    let config = config("true", "false")
        .replace(
            "wait: { type: boolean }",
            "wait: { type: boolean, default: true }",
        )
        .replace(
            "          - release: { wait: false }\n",
            "          - release\n",
        );
    assert!(
        config.contains("default: true") && config.contains("- release\n"),
        "{config}"
    );
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config)
        .write("src/a.txt", "a\n")
        .write("ci/wait.sh", "echo wait\n")
        .write("ci/no-wait.sh", "echo no wait\n");
    repo.commit("initial");
    let off = hash(&repo, "off");
    repo.write("ci/wait.sh", "echo wait longer\n");
    repo.commit("change the wait script");
    let after = hash(&repo, "off");
    assert_ne!(
        off, after,
        "the default is true, so the job runs ci/wait.sh"
    );
    repo.write("ci/no-wait.sh", "echo no wait at all\n");
    repo.commit("change the no-wait script");
    assert_eq!(after, hash(&repo, "off"), "and never ci/no-wait.sh");
}
