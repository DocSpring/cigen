//! `trust_inputs` and `strict_inputs` (`cigen::inputs::trust`): a step cigen refuses is an error
//! under `strict_inputs` (the default), a note when the step holds `trust_inputs`, and set aside
//! with a warning under `strict_inputs: false`. The reason and the step's text are hashed, as is
//! every file the step names.

mod support;

use support::fixture_repo::FixtureRepo;

/// A line the grammar refuses: links written at names cigen can't see.
const LINKS: &str = "for dir in /opt/app/plugins/*/gems; do name=$(basename \"$(dirname \"$dir\")\"); \
                     ln -s \"$dir\" \"plugins/$name/gems\"; done";

/// A `run:` step named `name` holding `script`, with `extra` lines beside it.
fn step(name: &str, script: &str, extra: &str) -> String {
    let extra: String = extra
        .lines()
        .map(|line| format!("            {line}\n"))
        .collect();
    format!("          - name: {name}\n            run: {script:?}\n{extra}")
}

fn trusted(name: &str, script: &str, reason: &str) -> String {
    step(name, script, &format!("trust_inputs: {reason:?}"))
}

/// The config of job `test`, with `top` lines at the top and `job` lines in the job.
fn config(top: &str, job: &str, steps: &[String]) -> String {
    format!(
        "provider: github\n{top}workflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n{job}        \
         inputs: ['src/**']\n        steps:\n{}",
        steps.concat()
    )
}

fn repo(config: &str, script: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/run_me.sh", script);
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

/// `validate --format json` for `config`.
fn validate(config: &str) -> serde_json::Value {
    let output = run(
        &repo(config, "echo one\n"),
        &["validate", "--format", "json"],
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

/// The messages of `validate`'s warnings with `code`, for a config that loads.
fn warnings(config: &str, code: &str) -> Vec<String> {
    let report = validate(config);
    assert_eq!(report["valid"], true, "{report}");
    (report["warnings"].as_array().unwrap().iter())
        .filter(|warning| warning["code"] == code)
        .map(|warning| warning["message"].as_str().unwrap().to_string())
        .collect()
}

fn hash(config: &str, script: &str) -> String {
    let output = run(&repo(config, script), &["hash", "--job", "test"]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_refused_step_is_an_error_in_generate_and_validate_by_default() {
    let text = config(
        "",
        "",
        &[step("Link gems", LINKS, ""), step("Test", "make", "")],
    );
    let repo = repo(&text, "echo one\n");
    for args in [&["validate"][..], &["generate"][..]] {
        let output = run(&repo, args);
        assert!(!output.status.success(), "{args:?}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        for part in [
            ".cigen/config.yml (at workflows.ci.jobs.test.steps.0)",
            "job `test` (workflow `ci`), step 0 `Link gems`",
            "a path built from a variable",
            "trust_inputs: \"<why this step's effects are covered by the job's inputs>\"",
            "or set `strict_inputs: false` (for the job or the project)",
            "set `always_run: true` on the job instead",
        ] {
            assert!(stderr.contains(part), "{args:?} lacks {part}: {stderr}");
        }
    }
    let report = validate(&text);
    assert_eq!(report["valid"], false, "{report}");
    assert_eq!(report["errors"][0]["code"], "refused_step", "{report}");
    // A step with no name is named by its index and first line.
    let unnamed = config_with_unnamed();
    let errors = validate(&unnamed)["errors"].to_string();
    assert!(errors.contains("step 1 (`eval"), "{errors}");
}

fn config_with_unnamed() -> String {
    config(
        "",
        "",
        &[
            step("Test", "make", ""),
            "          - run: eval \"$CMD\"\n".to_string(),
        ],
    )
}

#[test]
fn trust_inputs_lets_the_job_skip_and_its_reason_and_text_are_hashed() {
    let steps = [trusted("Link gems", LINKS, "links gems from the image")];
    let trusted_config = config("", "", &steps);
    assert_eq!(validate(&trusted_config)["valid"], true);
    assert!(warnings(&trusted_config, "job_never_skips").is_empty());
    let first = hash(&trusted_config, "echo one\n");
    assert_eq!(first, hash(&trusted_config, "echo one\n"), "stable");
    let reason = config(
        "",
        "",
        &[trusted("Link gems", LINKS, "links the image's gems")],
    );
    assert_ne!(
        first,
        hash(&reason, "echo one\n"),
        "editing the reason moves it"
    );
    let edited = LINKS.replace("gems\"; done", "gems\" || true; done");
    let text = config(
        "",
        "",
        &[trusted("Link gems", &edited, "links gems from the image")],
    );
    assert_ne!(
        first,
        hash(&text, "echo one\n"),
        "editing the step moves it"
    );
}

#[test]
fn a_file_the_trusted_step_names_is_still_an_input() {
    for script in [
        format!("{LINKS}; sh tools/run_me.sh"),
        // A glob the grammar never read: every file it matches is hashed.
        "for f in tools/*.sh; do eval \"sh $f\"; done".to_string(),
    ] {
        let text = config("", "", &[trusted("Run", &script, "runs the tools")]);
        assert_eq!(validate(&text)["valid"], true, "{script}");
        assert_ne!(
            hash(&text, "echo one\n"),
            hash(&text, "echo two\n"),
            "{script}: editing the script it runs must move the hash"
        );
    }
}

#[test]
fn an_input_change_moves_a_trusted_jobs_hash() {
    let text = config("", "", &[trusted("Link gems", LINKS, "links gems")]);
    let repo = repo(&text, "echo one\n");
    let before = run(&repo, &["hash", "--job", "test"]);
    repo.write("src/lib.rs", "pub fn two() {}\n");
    repo.commit("edit");
    let after = run(&repo, &["hash", "--job", "test"]);
    assert_ne!(before.stdout, after.stdout);
}

#[test]
fn strict_inputs_false_sets_the_step_aside_with_a_warning() {
    for (top, job) in [
        ("strict_inputs: false\n", ""),
        ("", "        strict_inputs: false\n"),
    ] {
        let text = config(top, job, &[step("Link gems", LINKS, "")]);
        let set_aside = warnings(&text, "step_set_aside");
        assert_eq!(set_aside.len(), 1, "{top}{job}");
        assert!(
            set_aside[0].contains("step 0 `Link gems`"),
            "{}",
            set_aside[0]
        );
        assert!(
            set_aside[0].contains("a path built from a variable"),
            "{}",
            set_aside[0]
        );
        assert!(warnings(&text, "job_never_skips").is_empty(), "{top}{job}");
        // `--strict` doesn't fail on a step set aside on purpose.
        let repo = repo(&text, "echo one\n");
        assert!(run(&repo, &["validate", "--strict"]).status.success());
        assert!(run(&repo, &["generate"]).status.success());
    }
}

#[test]
fn a_job_overrides_the_project_and_its_workflow_either_way() {
    let refused = [step("Link gems", LINKS, "")];
    // The project sets it aside, the job is strict again.
    let strict = config(
        "strict_inputs: false\n",
        "        strict_inputs: true\n",
        &refused,
    );
    assert_eq!(validate(&strict)["valid"], false);
    // The project is strict (by default), the job sets it aside.
    let lenient = config("", "        strict_inputs: false\n", &refused);
    assert_eq!(validate(&lenient)["valid"], true);
    // A workflow's setting holds for its jobs, and a job's overrides it.
    let workflow = |job: &str| {
        config("", job, &refused).replace(
            "  ci:\n    jobs:",
            "  ci:\n    strict_inputs: false\n    jobs:",
        )
    };
    assert_eq!(validate(&workflow(""))["valid"], true);
    assert_eq!(
        validate(&workflow("        strict_inputs: true\n"))["valid"],
        false
    );
}

#[test]
fn trust_inputs_on_a_step_cigen_reads_is_a_warning() {
    let text = config(
        "",
        "",
        &[trusted("Test", "sh tools/run_me.sh", "runs a script")],
    );
    let unneeded = warnings(&text, "trust_inputs_unneeded");
    assert_eq!(unneeded.len(), 1);
    assert!(unneeded[0].contains("step 0 `Test`"), "{}", unneeded[0]);
}

#[test]
fn vouch_is_an_unknown_key() {
    let text = config("", "", &[step("Link gems", LINKS, "vouch: links gems")]);
    let report = validate(&text);
    assert_eq!(report["valid"], false, "{report}");
    let errors = report["errors"].as_array().unwrap();
    assert!(
        errors.iter().any(|error| error["code"] == "unknown_key"
            && error["message"].as_str().unwrap().contains("`vouch`")),
        "{report}"
    );
}

#[test]
fn explain_lists_the_trusted_steps() {
    let repo = repo(
        &config("", "", &[trusted("Link gems", LINKS, "links gems")]),
        "",
    );
    let output = run(&repo, &["explain", "test"]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("Trusted steps"), "{text}");
    assert!(
        text.contains("step 0 `Link gems`: \"links gems\""),
        "{text}"
    );
    assert!(
        text.contains("refused: a path built from a variable"),
        "{text}"
    );
}

#[test]
fn the_generated_workflow_holds_no_trust_inputs() {
    let text = config(
        "",
        "",
        &[
            trusted("Link gems", LINKS, "links gems"),
            "          - uses: ./.github/actions/x\n            trust_inputs: runs only tools\n"
                .to_string(),
        ],
    );
    let repo = repo(&text, "");
    repo.write(
        ".github/actions/x/action.yml",
        "name: x\nruns:\n  using: node20\n  main: index.js\n",
    );
    repo.commit("action");
    repo.generate();
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    assert!(!workflow.contains("trust_inputs"), "{workflow}");
    assert!(workflow.contains("ln -s"), "{workflow}");
}
