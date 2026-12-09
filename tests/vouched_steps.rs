//! #431: `vouch: "<reason>"` on a `run:` step the strict grammar refuses turns the refusal into a
//! note, so the job can skip. The reason and the step's text are hashed, every file the step
//! names still is, and the steps after it are read as if it may have written anything outside
//! the project.

mod support;

use support::fixture_repo::FixtureRepo;

/// Step 1 of the Rails CI in #431: links written at names cigen can't see.
const LINKS: &str = "for dir in /opt/app/plugins/*/gems; do name=$(basename \"$(dirname \"$dir\")\"); \
                     ln -s \"$dir\" \"plugins/$name/gems\"; done";

/// A `run:` step holding `script`, with `extra` keys beside it (`vouch: …`).
fn step(script: &str, extra: &str) -> String {
    let indented: String = script
        .lines()
        .map(|line| format!("              {line}\n"))
        .collect();
    let extra: String = extra
        .lines()
        .map(|line| format!("            {line}\n"))
        .collect();
    format!("          - run: |\n{indented}{extra}")
}

fn vouched(script: &str, reason: &str) -> String {
    step(script, &format!("vouch: {reason:?}"))
}

fn config(steps: &[String]) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n{}",
        steps.concat()
    )
}

/// A repository with the job's `steps`, and `tools/run_me.sh` holding `script`.
fn repo(steps: &[String], script: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config(steps))
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/run_me.sh", script)
        .write("tools/other.sh", "echo other\n");
    repo.commit("initial");
    repo
}

/// `validate --format json` for `steps`.
fn validate(steps: &[String]) -> serde_json::Value {
    let repo = repo(steps, "echo one\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).unwrap()
}

/// The message of `validate`'s warning with `code`, if any.
fn warning(steps: &[String], code: &str) -> Option<String> {
    let report = validate(steps);
    assert_eq!(report["valid"], true, "{report}");
    report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|warning| warning["code"] == code)
        .map(|warning| warning["message"].as_str().unwrap().to_string())
}

fn never_skips(steps: &[String]) -> Option<String> {
    warning(steps, "job_never_skips")
}

fn hash(steps: &[String], script: &str) -> String {
    let repo = repo(steps, script);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_vouch_lets_a_refused_step_skip_and_its_reason_and_text_are_hashed() {
    let plain = [step(LINKS, "")];
    assert!(never_skips(&plain).is_some(), "the step is refused");

    let steps = [vouched(LINKS, "links gems from the image")];
    assert_eq!(never_skips(&steps), None);
    let first = hash(&steps, "echo one\n");
    assert_eq!(first, hash(&steps, "echo one\n"), "the hash is stable");
    assert_ne!(
        first,
        hash(&[vouched(LINKS, "links the image's gems")], "echo one\n"),
        "editing the reason moves the hash"
    );
    let edited = LINKS.replace("gems\"; done", "gems\" || true; done");
    assert_ne!(
        first,
        hash(
            &[vouched(&edited, "links gems from the image")],
            "echo one\n"
        ),
        "editing the step moves the hash"
    );
}

#[test]
fn a_file_the_vouched_step_names_is_still_hashed() {
    for script in [
        format!("{LINKS}\nsh tools/run_me.sh"),
        // A glob the grammar never read: every file it matches is hashed.
        "for f in tools/*.sh; do sh \"$f\"; done".to_string(),
    ] {
        let steps = [vouched(&script, "runs the tools")];
        assert_eq!(never_skips(&steps), None, "{script}");
        assert_ne!(
            hash(&steps, "echo one\n"),
            hash(&steps, "echo two\n"),
            "{script}: editing the script it runs must move the hash"
        );
    }
}

#[test]
fn a_vouch_never_covers_another_step() {
    let vouch = vouched(LINKS, "links gems from the image");
    for later in [
        // Refused on its own.
        "eval \"$CMD\"",
        // A path outside the project, which the vouched step may have written.
        "make -f /tmp/rules.mk",
    ] {
        let warning = never_skips(&[vouch.clone(), step(later, "")]);
        assert!(warning.is_some(), "{later} was read");
    }
    // A vouch covers its own step, not what it leaves behind: a later step that runs anything
    // makes the job run, unless vouched for too.
    let warning = never_skips(&[vouch.clone(), step("sh tools/run_me.sh", "")]).unwrap();
    assert!(
        warning.contains("which may have written project files"),
        "{warning}"
    );
    let both = [
        vouch.clone(),
        vouched("sh tools/run_me.sh", "runs a project script"),
    ];
    assert_eq!(never_skips(&both), None);
    // One that only prints may follow it.
    assert_eq!(never_skips(&[vouch.clone(), step("echo done", "")]), None);
    // After a vouched step that names `$GITHUB_ENV`, no later step is read.
    let env = vouched(
        "bus=$(dbus-daemon --session --fork --print-address)\n\
         echo \"DBUS_SESSION_BUS_ADDRESS=$bus\" >> \"$GITHUB_ENV\"",
        "starts a session bus",
    );
    let warning = never_skips(&[env.clone(), step("sh tools/run_me.sh", "")]).unwrap();
    assert!(warning.contains("`$GITHUB_ENV`"), "{warning}");
    // Unless it's vouched for too.
    let both = [env, vouched("sh tools/run_me.sh", "runs a project script")];
    assert_eq!(never_skips(&both), None);
}

#[test]
fn a_vouched_step_that_may_change_directory_stays_refused() {
    let steps = [vouched("cd tools && eval \"$CMD\"", "runs a tool")];
    assert!(never_skips(&steps).is_some());
    let note = warning(&steps, "vouched_step").unwrap();
    assert!(note.contains("can't cover"), "{note}");
}

#[test]
fn validate_warns_for_each_vouched_step() {
    let steps = [
        vouched(LINKS, "links gems from the image"),
        vouched("sh tools/run_me.sh", "runs a project script"),
    ];
    let report = validate(&steps);
    let messages: Vec<&str> = report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|warning| warning["code"] == "vouched_step")
        .map(|warning| warning["message"].as_str().unwrap())
        .collect();
    assert_eq!(messages.len(), 2, "{report}");
    assert!(messages[0].contains("\"links gems from the image\""));
    assert!(
        messages[0].contains("the vouch overrides: a path built from a variable"),
        "{}",
        messages[0]
    );
    assert!(
        messages[1]
            .contains("the vouch overrides: a command that may run something after a vouched step"),
        "{}",
        messages[1]
    );
    let alone = validate(&[vouched("sh tools/run_me.sh", "runs a project script")]);
    assert!(alone.to_string().contains("overrides nothing"), "{alone}");
    // `--strict` doesn't fail on a vouch alone.
    let repo = repo(&steps[..1], "echo one\n");
    support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--strict"])
        .assert()
        .success();
}

#[test]
fn explain_lists_the_vouched_steps() {
    let repo = repo(&[vouched(LINKS, "links gems from the image")], "echo one\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("Vouched steps"), "{text}");
    assert!(text.contains("\"links gems from the image\""), "{text}");
    assert!(text.contains("refused, now a note: "), "{text}");
}

#[test]
fn the_generated_workflow_holds_no_vouch() {
    let repo = repo(&[vouched(LINKS, "links gems from the image")], "echo one\n");
    repo.generate();
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    assert!(!workflow.contains("vouch"), "{workflow}");
    assert!(workflow.contains("ln -s"), "{workflow}");
}

#[test]
fn replay_counts_the_vouched_steps() {
    let steps = [vouched(LINKS, "links gems from the image")];
    let repo = repo(&steps, "echo one\n");
    for n in 0..2 {
        repo.write("README.md", &format!("{n}\n"));
        repo.commit("docs");
    }
    let report = support::replay::report(repo.path(), &["--last", "3"], &[]);
    assert_eq!(support::replay::counts(&report, "test"), (1, 2));
    assert_eq!(report["totals"]["vouched_steps"], 1);
    assert_eq!(report["totals"]["vouched_jobs"], 1);
}

#[test]
fn a_vouched_step_in_a_command_counts_before_every_step_of_the_job() {
    // The job's own steps are read before the command's, though the call runs first.
    let commands = "commands:\n  link_gems:\n    steps:\n      - run: |\n          \
                    for d in /opt/*; do ln -s \"$d\" \"plugins/$(basename \"$d\")\"; done\n        \
                    vouch: links gems from the image\n";
    let text = |later: &str| {
        format!(
            "provider: github\n{commands}workflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n          - link_gems\n          - run: {later}\n"
        )
    };
    let never_skips = |later: &str| {
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", &text(later))
            .write("src/lib.rs", "\n")
            .write("tools/run_me.sh", "echo one\n");
        repo.commit("initial");
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["validate", "--format", "json"])
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["valid"], true, "{report}");
        report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning["code"] == "job_never_skips")
    };
    assert!(never_skips("make -f /tmp/rules.mk"));
    // A vouch covers its own step, not what it leaves behind, before or after it here.
    assert!(never_skips("sh tools/run_me.sh"));
    assert!(!never_skips("echo done"));
}
