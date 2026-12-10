//! #595 after review: a step refused for what earlier steps left (a write cigen can't name, a
//! file that writes `$GITHUB_ENV`, git hooks) names every one of them in one error, and trusting
//! each step it names makes the job valid under `--strict`, with no "remove it" warning, and able
//! to skip. A trust on such a step that no later step needed still gets that warning.

mod support;

use support::fixture_repo::FixtureRepo;

/// A step that runs a file writing `$GITHUB_ENV`.
const ENV_FILE: &str = "run: sh tools/setenv.sh";
/// A step that writes a file cigen can't name.
const UNNAMED: &str = "run: cp src/lib.rs \"src/lib-${{ job.check_run_id }}.rs\"";
/// A step that installs git hooks.
const HOOKS: &str = "run: pre-commit install";
/// A step that runs a project script, refused after either of the first two.
const RUNS_SCRIPT: &str = "run: sh tools/run_me.sh";
/// A step that runs git, refused after hooks are installed.
const RUNS_GIT: &str = "run: git diff --exit-code";

const TRUSTED: &str = "\n            trust_inputs: its effects are in the inputs";

fn config(steps: &[&str]) -> String {
    let steps: String = steps
        .iter()
        .map(|step| format!("          - {step}\n"))
        .collect();
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**', 'tools/**']\n        steps:\n{steps}"
    )
}

fn repo(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n")
        .write(
            "tools/setenv.sh",
            "echo \"COLOUR=blue\" >> \"$GITHUB_ENV\"\n",
        )
        .write("tools/run_me.sh", "echo garden\n")
        .write(
            ".github/actions/gitty/action.yml",
            "name: gitty\nruns:\n  using: composite\n  steps:\n    - run: git commit -m x\n      shell: bash\n",
        );
    repo.commit("initial");
    repo
}

fn validate(config: &str) -> serde_json::Value {
    let repo = repo(config);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).unwrap()
}

/// `validate --strict` passes, nothing warns, and the generated job has a skip flow.
fn assert_trust_needed(config: &str) {
    let repo = repo(config);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--strict"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{config}\n{stderr}");
    assert!(!stderr.contains("remove it"), "{stderr}");
    repo.generate();
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    assert!(workflow.contains("Skip job (cached)"), "{workflow}");
}

fn trusted(step: &str) -> String {
    format!("{step}{TRUSTED}")
}

#[test]
fn trusting_the_step_the_error_names_makes_the_job_valid_and_able_to_skip() {
    for (writer, later) in [
        (ENV_FILE, RUNS_SCRIPT),
        (UNNAMED, RUNS_SCRIPT),
        (HOOKS, RUNS_GIT),
        (HOOKS, "uses: ./.github/actions/gitty"),
    ] {
        // The error names the writer, at its step.
        let report = validate(&config(&[writer, later]));
        let errors = report["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{report}");
        assert_eq!(
            errors[0]["path"].to_string(),
            r#"["workflows","ci","jobs","test","steps","0"]"#,
            "{report}"
        );
        let message = errors[0]["message"].as_str().unwrap();
        assert!(
            message.contains("cigen can't follow what it leaves for later steps"),
            "{message}"
        );
        // Following its advice literally is enough.
        assert_trust_needed(&config(&[&trusted(writer), later]));
    }
}

#[test]
fn a_trusted_writer_no_later_step_needed_still_warns() {
    for writer in [ENV_FILE, UNNAMED, HOOKS] {
        let report = validate(&config(&[&trusted(writer)]));
        assert_eq!(report["valid"], true, "{report}");
        assert!(
            report["warnings"]
                .to_string()
                .contains("trust_inputs_unneeded"),
            "{writer}: {report}"
        );
    }
}

#[test]
fn one_error_names_every_writer_a_later_step_was_refused_for() {
    let report = validate(&config(&[UNNAMED, ENV_FILE, RUNS_SCRIPT]));
    let paths: Vec<String> = (report["errors"].as_array().unwrap().iter())
        .map(|error| error["path"].to_string())
        .collect();
    assert_eq!(
        paths,
        [
            r#"["workflows","ci","jobs","test","steps","0"]"#,
            r#"["workflows","ci","jobs","test","steps","1"]"#
        ],
        "{report}"
    );
    // Trusting one leaves the other refused; trusting both is enough.
    let one = validate(&config(&[&trusted(UNNAMED), ENV_FILE, RUNS_SCRIPT]));
    assert_eq!(one["errors"].as_array().unwrap().len(), 1, "{one}");
    assert_trust_needed(&config(&[
        &trusted(UNNAMED),
        &trusted(ENV_FILE),
        RUNS_SCRIPT,
    ]));
}

/// A job whose refused step runs once per matrix entry, with a different directory in each.
fn matrix(extra: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**', 'tools/**']\n        matrix:\n          dir: [src, '../outside', tools]\n        \
         steps:\n          - run: cd ${{{{ matrix.dir }}}} && sh ../tools/run_me.sh{extra}\n"
    )
}

#[test]
fn a_matrix_step_is_one_origin_for_every_entry() {
    let report = validate(&matrix(""));
    let errors = report["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1, "{report}");
    assert!(
        errors[0]["message"]
            .as_str()
            .unwrap()
            .contains("${{ matrix.dir }}"),
        "{report}"
    );
    let repo = repo(&matrix(TRUSTED));
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--strict"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(!stderr.contains("warning"), "{stderr}");
}

#[test]
fn each_note_and_warning_prints_once() {
    // `build` always runs for a refused step; two jobs need it, and it runs a matrix.
    let config = "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: ubuntu-latest\n        \
                  inputs: ['src/**']\n        strict_inputs: false\n        matrix:\n          size: [small, large]\n        \
                  steps:\n          - run: eval \"echo ${{ matrix.size }}\"\n      noin:\n        image: ubuntu-latest\n        \
                  steps:\n          - run: make\n      check:\n        image: ubuntu-latest\n        inputs: ['src/**']\n        \
                  needs: [noin]\n        steps:\n          - run: make\n      lint:\n        image: ubuntu-latest\n        \
                  inputs: ['src/**']\n        needs: [noin]\n        steps:\n          - run: make lint\n";
    let repo = repo(config);
    for command in [&["validate"][..], &["generate", "--config", ".cigen"]] {
        let output = support::cigen()
            .current_dir(repo.path())
            .args(command)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        let lines: Vec<&str> = (stderr.lines())
            .filter(|line| line.starts_with("note:") || line.starts_with("warning:"))
            .collect();
        assert!(!lines.is_empty(), "{stderr}");
        let mut unique = lines.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(lines.len(), unique.len(), "{command:?}:\n{stderr}");
    }
}

#[test]
fn vouch_anywhere_a_key_can_be_suggests_trust_inputs() {
    let job =
        config(&[RUNS_SCRIPT]).replace("        steps:", "        vouch: legacy\n        steps:");
    let top = format!("vouch: legacy\n{}", config(&[RUNS_SCRIPT]));
    for text in [job, top] {
        let report = validate(&text);
        let error = &report["errors"][0];
        assert_eq!(error["code"], "unknown_key", "{report}");
        assert!(
            error["suggestion"]
                .as_str()
                .unwrap()
                .contains("`trust_inputs`, which goes on the step cigen refuses"),
            "{report}"
        );
    }
    // An action's own input named `vouch` is the action's.
    let input =
        config(&["uses: docker/login-action@v3\n            with:\n              vouch: maybe"]);
    let report = validate(&input);
    assert!(!report.to_string().contains("`vouch`"), "{report}");
}

#[test]
fn a_trusted_step_still_leaves_what_cigen_follows_for_later_steps() {
    // Step 0 is refused for `cd "$D"`, but cigen reads its named download and its link: a later
    // step that runs through either is refused on its own, trusted step 0 or not.
    for (writer, later, why) in [
        (
            "run: 'curl -fsSL https://example.com/x -o tools/dl.sh; cd \"$D\"'",
            "run: sh tools/dl.sh",
            "a file the step wrote",
        ),
        (
            "run: 'ln -s tools lnk && cd \"$D\"'",
            "run: sh lnk/run_me.sh",
            "a path through a symbolic link the job made",
        ),
    ] {
        let report = validate(&config(&[&trusted(writer), later]));
        let errors = report["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{writer}: {report}");
        assert_eq!(
            errors[0]["path"].to_string(),
            r#"["workflows","ci","jobs","test","steps","1"]"#,
            "{report}"
        );
        assert!(
            errors[0]["message"].as_str().unwrap().contains(why),
            "{report}"
        );
    }
}

#[test]
fn a_writer_set_aside_says_cigen_cant_follow_what_it_leaves() {
    let text = config(&[ENV_FILE, RUNS_SCRIPT]).replace(
        "        steps:",
        "        strict_inputs: false\n        steps:",
    );
    let report = validate(&text);
    assert_eq!(report["valid"], true, "{report}");
    let warnings = report["warnings"].to_string();
    assert!(
        warnings.contains("cigen can't follow what it leaves for later steps"),
        "{report}"
    );
    assert!(!warnings.contains("cigen can't read all of it"), "{report}");
}
