//! #626 review: trust covers only what cigen can't follow. What it can read of a trusted or
//! set-aside step (files written by name, links made) is carried to later steps as from any step,
//! before the point the step is refused and after it, so a later step that runs a downloaded
//! script or a path through such a link is refused on its own. Reading on never accepts the
//! refused step itself.

mod support;

use support::fixture_repo::FixtureRepo;

/// A download by name.
const CURL: &str = "curl -fsSL https://example.com/x -o tools/dl.sh";
/// A link into the project.
const LINK: &str = "ln -s tools lnk";
/// Runs the download.
const RUNS_DOWNLOAD: &str = "run: sh tools/dl.sh";
/// Runs a script through the link.
const RUNS_LINK: &str = "run: sh lnk/run_me.sh";
const WROTE: &str = "a file the step wrote";
const THROUGH_LINK: &str = "a path through a symbolic link the job made";

fn config(job_keys: &str, steps: &[&str]) -> String {
    let steps: String = steps
        .iter()
        .map(|step| format!("          - {step}\n"))
        .collect();
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**', 'tools/**']\n{job_keys}        steps:\n{steps}"
    )
}

fn validate(config: &str) -> serde_json::Value {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/run_me.sh", "echo garden\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).unwrap()
}

/// Step 0 runs `script`, refused somewhere, then step 1 runs `later`, which must be refused for
/// `why`.
fn cases() -> Vec<(String, &'static str, &'static str)> {
    let step = |script: String| format!("run: {script:?}");
    vec![
        // Refused for a move after the write.
        (step(format!("{CURL}; cd \"$D\"")), RUNS_DOWNLOAD, WROTE),
        (
            step(format!("{LINK} && cd \"$D\"")),
            RUNS_LINK,
            THROUGH_LINK,
        ),
        // Refused in the parse after the write.
        (step(format!("{CURL} && sh \"$GEN\"")), RUNS_DOWNLOAD, WROTE),
        (step(format!("{CURL}; eval \"$X\"")), RUNS_DOWNLOAD, WROTE),
        (
            step(format!("{LINK} && sh \"$GEN\"")),
            RUNS_LINK,
            THROUGH_LINK,
        ),
        // Refused before the write: cigen reads on past the refusal.
        (step(format!("eval \"$X\"; {CURL}")), RUNS_DOWNLOAD, WROTE),
        (
            step(format!("eval \"$X\"; {LINK}")),
            RUNS_LINK,
            THROUGH_LINK,
        ),
        (
            step(format!("if eval \"$X\"; then true; fi\n{CURL}")),
            RUNS_DOWNLOAD,
            WROTE,
        ),
        // Refused before reading anything (a here-doc): its lines are read one by one.
        (
            step(format!("cat <<EOF\nhello\nEOF\n{CURL}")),
            RUNS_DOWNLOAD,
            WROTE,
        ),
    ]
}

#[test]
fn a_trusted_step_still_leaves_what_cigen_follows_for_later_steps() {
    for (writer, later, why) in cases() {
        let trusted =
            format!("{writer}\n            trust_inputs: it reads only what the inputs hold");
        let report = validate(&config("", &[&trusted, later]));
        let errors = report["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{writer}: {report}");
        assert_eq!(
            errors[0]["path"].to_string(),
            r#"["workflows","ci","jobs","test","steps","1"]"#,
            "{writer}: {report}"
        );
        assert!(
            errors[0]["message"].as_str().unwrap().contains(why),
            "{writer}: {report}"
        );
    }
}

#[test]
fn reading_on_past_a_refusal_never_accepts_the_step() {
    for (writer, later, _) in cases() {
        let report = validate(&config("", &[&writer, later]));
        let paths: Vec<String> = (report["errors"].as_array().unwrap().iter())
            .map(|error| error["path"].to_string())
            .collect();
        assert!(
            paths.contains(&r#"["workflows","ci","jobs","test","steps","0"]"#.to_string()),
            "{writer}: {report}"
        );
    }
}

#[test]
fn a_step_set_aside_still_leaves_what_cigen_follows_for_later_steps() {
    // Under `strict_inputs: false` step 1 is set aside with its own warning, not passed silently.
    for (writer, later, why) in cases() {
        let report = validate(&config("        strict_inputs: false\n", &[&writer, later]));
        let step_1: Vec<&serde_json::Value> = (report["warnings"].as_array().unwrap().iter())
            .filter(|warning| {
                let message = warning["message"].as_str().unwrap();
                message.contains("step 1") && message.contains(why)
            })
            .collect();
        assert_eq!(step_1.len(), 1, "{writer}: {report}");
        assert_eq!(step_1[0]["code"], "step_set_aside", "{report}");
    }
}
