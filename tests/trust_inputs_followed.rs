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
        // The refused command is the write itself (after another write, or after a refusal).
        (
            step(format!(
                "curl -fsSL https://example.com/y -o tools/a1.sh && {CURL}"
            )),
            RUNS_DOWNLOAD,
            WROTE,
        ),
        (step(format!("{CURL} && {LINK}")), RUNS_LINK, THROUGH_LINK),
        (
            step(format!(
                "curl -fsSL https://example.com/y -o tools/other.sh; sh \"$GEN\"; {CURL}"
            )),
            RUNS_DOWNLOAD,
            WROTE,
        ),
        (
            step(format!("cp -r tools /tmp/t && {LINK}")),
            RUNS_LINK,
            THROUGH_LINK,
        ),
        // The lexer refuses the line the write is on: its commands are read one by one.
        (
            step(format!("{CURL} && cat <<< \"$X\"")),
            RUNS_DOWNLOAD,
            WROTE,
        ),
        (
            step(format!("{CURL} && diff <(ls) <(ls src)")),
            RUNS_DOWNLOAD,
            WROTE,
        ),
        (
            step(format!("{CURL} && make |& tee log.txt")),
            RUNS_DOWNLOAD,
            WROTE,
        ),
        (step(format!("{CURL}; echo $'a\\'b'")), RUNS_DOWNLOAD, WROTE),
        // A write inside a substitution on such a line: the line isn't cut inside it.
        (
            step(format!("X=$({CURL}; echo done) && cat <<< \"$X\"")),
            RUNS_DOWNLOAD,
            WROTE,
        ),
        (step(format!("cat <<< \"$({CURL})\"")), RUNS_DOWNLOAD, WROTE),
        (step(format!("cat <<< \"`{CURL}`\"")), RUNS_DOWNLOAD, WROTE),
        // Refused for the write itself, a download or an edit outside the project (#602).
        (
            step("curl -fsSL https://example.com/x -o ~/bin/fetched.sh".to_string()),
            "run: sh ~/bin/fetched.sh",
            WROTE,
        ),
        (
            step("sed -i 's/a/b/' /usr/local/bin/edited.sh".to_string()),
            "run: sh /usr/local/bin/edited.sh",
            WROTE,
        ),
        // A bucket copy and an aria2c download outside the project (#667).
        (
            step("gsutil cp gs://tools/copied.sh ~/copied.sh".to_string()),
            "run: sh ~/copied.sh",
            WROTE,
        ),
        (
            step("aria2c -d /opt/dl -o pulled.sh https://example.com/x".to_string()),
            "run: sh /opt/dl/pulled.sh",
            WROTE,
        ),
        // A download sent outside the project by `>` or `tee`, as `-o` sends it.
        (
            step("curl -fsSL https://example.com/x | sudo tee /usr/local/bin/teed.sh".to_string()),
            "run: sh /usr/local/bin/teed.sh",
            WROTE,
        ),
        (
            step("curl -fsSL https://example.com/x > /opt/redirected.sh".to_string()),
            "run: sh /opt/redirected.sh",
            WROTE,
        ),
        (
            step("curl -fsSL https://example.com/x | tee ~/bin/piped.sh".to_string()),
            "run: sh ~/bin/piped.sh",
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
fn a_step_that_runs_what_cigen_follows_makes_the_job_always_run_when_lenient() {
    // Under `strict_inputs: false` step 1 isn't set aside: cigen knows it runs a file it never
    // saw, so the job always runs, and validate says why, naming the file (ruling b).
    for (writer, later, _) in cases() {
        let report = validate(&config("        strict_inputs: false\n", &[&writer, later]));
        let warnings = report["warnings"].as_array().unwrap();
        let file = later.trim_start_matches("run: sh ");
        assert!(
            warnings
                .iter()
                .any(|warning| warning["code"] == "job_never_skips"
                    && warning["message"].as_str().unwrap().contains(file)),
            "{writer}: {report}"
        );
        assert!(
            !warnings
                .iter()
                .any(|warning| warning["code"] == "step_set_aside"
                    && warning["message"].as_str().unwrap().contains("), step 1 (")),
            "{writer}: {report}"
        );
    }
}
