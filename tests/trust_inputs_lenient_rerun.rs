//! #626 final review, end to end: under `strict_inputs: false` a step that downloads, or runs
//! what a pipe hands a shell, is never set aside, even after a part of the step cigen can't
//! read (a here-doc, an `eval`). When what's served changes and nothing in the commit does, the
//! job runs again, as it does on main.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

/// A here-doc, which the lexer can't split into tokens, so the step is read line by line.
const HERE_DOC: &str = "cat <<EOT > /tmp/note\n              hi\n              EOT";

/// A repository whose `test` job, set aside, runs `setup` (lines of a block scalar) and then
/// reads `~/.npmrc`, generated.
fn repo_with(setup: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: in_job\n    jobs:\n      \
             test:\n        image: rust:latest\n        inputs: ['src/**']\n        \
             strict_inputs: false\n        steps:\n          - name: Set up\n            \
             run: |\n              {setup}\n          \
             - run: {{ name: Run tests, command: sh src/test.sh }}\n"
        ),
    )
    .write("src/test.sh", "cat ~/.npmrc 2>/dev/null || true\n")
    .generate();
    repo
}

/// Runs `setup` (given the served file's URL) twice on one commit, changing what's served
/// between the runs: the second must run the tests too.
fn runs_again(served_name: &str, setup: impl Fn(&str) -> String) {
    let served = tempfile::tempdir().unwrap();
    let file = served.path().join(served_name);
    std::fs::write(&file, "echo one\n").unwrap();
    let url = format!("file://{}", file.display());
    let setup = setup(&url);
    let repo = repo_with(&setup);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(first.job("test").ran(TEST_STEP), "{setup}: {first}");
    std::fs::write(&file, "echo two\n").unwrap();
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        second.job("test").ran(TEST_STEP),
        "{setup}: what's served changed, so the job must run again\n{second}"
    );
}

#[test]
fn a_pipe_into_a_shell_after_a_here_doc_runs_again() {
    runs_again("install.sh", |url| {
        format!("{HERE_DOC}\n              curl -sSL {url} | sh")
    });
}

#[test]
fn a_download_outside_the_project_after_a_here_doc_runs_again() {
    runs_again("npmrc", |url| {
        format!("{HERE_DOC}\n              curl -sSLo ~/.npmrc {url}")
    });
}

#[test]
fn a_download_outside_the_project_after_an_eval_runs_again() {
    runs_again("npmrc", |url| {
        format!("eval \"$SETUP\"; curl -sSLo ~/.npmrc {url}")
    });
}

#[test]
fn a_download_sent_outside_by_a_redirect_or_tee_runs_again() {
    runs_again("npmrc", |url| format!("curl -sSL {url} > ~/.npmrc"));
    runs_again("npmrc", |url| format!("curl -sSL {url} | tee ~/.npmrc"));
}

#[test]
fn a_download_that_climbs_out_of_the_project_runs_again() {
    runs_again("npmrc", |url| {
        format!("curl -sSLo ../x.cfg {url} && cp ../x.cfg ~/.npmrc")
    });
}

/// `cigen validate`'s warnings for a set-aside job whose one step runs `setup`.
fn lenient_warnings(setup: &str) -> Vec<serde_json::Value> {
    lenient_step("", "", &format!("name: Set up, command: '{setup}'"))
}

/// `cigen validate`'s warnings for a set-aside job with `job` among its keys and `workflow`
/// among its workflow's (`github: …`), whose first step is the flow mapping `fields`.
fn lenient_step(workflow: &str, job: &str, fields: &str) -> Vec<serde_json::Value> {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nstrict_inputs: false\nworkflows:\n  ci:\n{workflow}    jobs:\n      test:\n        \
             image: rust:latest\n        inputs: ['src/**']\n{job}        steps:\n          \
             - run: {{ {fields} }}\n          - run: sh src/test.sh\n"
        ),
    )
    .write("src/test.sh", "echo testing\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["valid"], true, "{fields}: {report}");
    report["warnings"].as_array().unwrap().clone()
}

#[test]
fn a_download_outside_the_project_in_any_form_never_skips() {
    for setup in [
        "curl -sSL https://example.com/npmrc > ~/.npmrc",
        "curl -sSL https://example.com/npmrc | tee ~/.npmrc",
        "wget -qO- https://example.com/k.asc | sudo tee /etc/apt/trusted.gpg.d/k.asc",
        "curl -o ../x.cfg https://example.com/x.cfg",
        "wget -qO ../x.cfg https://example.com/x.cfg",
        "aws s3 cp s3://bucket/x.cfg ../x.cfg",
        // Above the workspace root, by its variable or its expression (#731).
        "curl -fsSL https://example.com/npmrc -o \"$GITHUB_WORKSPACE/../.npmrc\"",
        "curl -fsSL https://example.com/npmrc -o \"${{ github.workspace }}/../.npmrc\"",
        "wget -qO \"$GITHUB_WORKSPACE/../x.cfg\" https://example.com/x.cfg",
        // The workspace's parent, by name or as the directory above, and a `cd` there (#738's
        // review).
        "curl -fsSL https://example.com/x.cfg -o \"$RUNNER_WORKSPACE/x.cfg\"",
        "curl -fsSL https://example.com/x.cfg -o \"${{ runner.workspace }}/x.cfg\"",
        "curl -o \"$(dirname \"$GITHUB_WORKSPACE\")/x.cfg\" https://example.com/x.cfg",
        "curl -o \"$(realpath ..)/x.cfg\" https://example.com/x.cfg",
        // A place cigen can't name, which may be another on each run (#616).
        "curl -fsSL https://example.com/x.cfg -o \"$X\"",
        "curl -fsSL https://example.com/x.cfg --output=\"$X/x.cfg\"",
        "cd .. && curl -fsSL https://example.com/x.cfg -o x.cfg",
        "cd \"$GITHUB_WORKSPACE/..\" && wget -q https://example.com/x.cfg",
        // Redirected there, or after a `cd` out of the project elsewhere (#746).
        "cd .. && curl -fsSL https://example.com/x.cfg > x.cfg",
        "cd .. && curl -fsSL https://example.com/x.cfg | tee x.cfg",
        "cd ~ && curl -fsSL https://example.com/x.cfg -o x.cfg",
        "cd $HOME && wget -q https://example.com/x.cfg",
        "cd && curl -fsSL https://example.com/x.cfg -o x.cfg",
        "cd / && curl -fsSL https://example.com/x.cfg -o x.cfg",
        "cd /etc && curl -fsSL https://example.com/x.cfg > x.cfg",
        // Past a first `cd` cigen can't follow, `..` inside an absolute path, and a variable
        // cigen can't see (#757).
        "cd /tmp && cd .. && curl -fsSL https://example.com/x.cfg -o x.cfg",
        "cd /tmp && mkdir -p a && cd a && cd ../.. && curl -fsSL https://example.com/x.cfg -o x.cfg",
        "cd \"$RUNNER_TEMP\" && cd /etc && curl -fsSL https://example.com/x.cfg -o x.cfg",
        "cd /tmp && cd ~ && curl -fsSL https://example.com/x.cfg -o x.cfg",
        "cd /tmp/../etc && curl -fsSL https://example.com/x.cfg -o x.cfg",
        "cd \"$RUNNER_TOOL_CACHE\" && curl -fsSL https://example.com/x.cfg -o x.cfg",
        "cd \"${TOOLS_DIR}\" && wget -q https://example.com/x.cfg",
        "cd /tmp && cd \"$RUNNER_TOOL_CACHE\" && curl -fsSL https://example.com/x.cfg -o x.cfg",
    ] {
        never_skips(&lenient_warnings(setup), setup);
    }
}

#[test]
fn a_download_in_a_working_directory_outside_the_project_never_skips() {
    for dir in [
        "..",
        "${{ github.workspace }}/..",
        "${{ runner.workspace }}",
        "~",
        "/etc",
    ] {
        for command in [
            "curl -fsSL https://example.com/x.cfg -o x.cfg",
            "wget -q https://example.com/x.cfg",
            "curl -fsSL https://example.com/x.cfg > x.cfg",
        ] {
            let fields = format!("command: '{command}', working-directory: '{dir}'");
            never_skips(&lenient_step("", "", &fields), &fields);
            let job = format!(
                "        github: {{ defaults: {{ run: {{ working-directory: '{dir}' }} }} }}\n"
            );
            never_skips(
                &lenient_step("", &job, &format!("command: '{command}'")),
                &job,
            );
        }
    }
}

/// Asserts the job never skips, and isn't set aside for a write outside the project.
fn never_skips(warnings: &[serde_json::Value], setup: &str) {
    let codes: Vec<&str> = (warnings.iter())
        .filter_map(|warning| warning["code"].as_str())
        .collect();
    assert!(codes.contains(&"job_never_skips"), "{setup}: {warnings:#?}");
    // A later step may still be set aside for a write cigen can't name, never this one for
    // the write outside the project.
    let aside_outside = warnings.iter().any(|warning| {
        warning["code"] == "step_set_aside"
            && (warning["message"].as_str())
                .is_some_and(|text| text.contains("outside the project"))
    });
    assert!(!aside_outside, "{setup}: {warnings:#?}");
}

#[test]
fn a_download_after_a_cd_that_stays_in_the_project_still_skips() {
    for setup in [
        "mkdir -p sub && cd sub && cd .. && curl -fsSL https://example.com/x.cfg -o x.cfg",
        // The download runs before the `cd`.
        "curl -fsSL https://example.com/x.cfg -o x.cfg && cd ..",
        "curl -o \"$(realpath .)/x.cfg\" https://example.com/x.cfg",
        // A `cd` cigen can't place, but not above the root.
        "cd \"$(mktemp -d)\" && curl -fsSL https://example.com/x.cfg -o x.cfg",
        "cd /tmp && curl -fsSL https://example.com/x.cfg -o x.cfg",
        "mkdir -p sub && cd sub && curl -fsSL https://example.com/x.cfg > x.cfg",
        // Within a temporary directory, past a first `cd` cigen can't follow (#757).
        "cd /tmp && mkdir -p a && cd a && curl -fsSL https://example.com/x.cfg -o x.cfg",
        "cd /tmp && cd \"$RUNNER_TEMP/x\" && curl -fsSL https://example.com/x.cfg -o x.cfg",
        "cd /tmp/a/../b && curl -fsSL https://example.com/x.cfg -o x.cfg",
        // A download before the later `cd` that leaves.
        "cd /tmp && curl -fsSL https://example.com/x.cfg -o x.cfg && cd ..",
        // Back where cigen can't tell, most often the project.
        "cd /tmp && cd - && curl -fsSL https://example.com/x.cfg -o x.cfg",
    ] {
        let warnings = lenient_warnings(setup);
        let never = (warnings.iter()).any(|warning| warning["code"] == "job_never_skips");
        assert!(!never, "{setup}: {warnings:#?}");
    }
}

#[test]
fn a_download_where_a_more_specific_working_directory_is_still_skips() {
    let download = "command: 'curl -fsSL https://example.com/x.cfg -o x.cfg'";
    let defaults = |dir: &str| {
        format!("github: {{ defaults: {{ run: {{ working-directory: '{dir}' }} }} }}\n")
    };
    // The step's own directory, in the project, over the job's outside it.
    let job = format!("        {}", defaults(".."));
    let fields = format!("{download}, working-directory: sub");
    // The job's, which cigen can't place but isn't outside, over the workflow's outside.
    let workflow = format!("    {}", defaults(".."));
    let inner = format!("        {}", defaults("$DIR"));
    for warnings in [
        lenient_step("", &job, &fields),
        lenient_step(&workflow, &inner, download),
    ] {
        let never = (warnings.iter()).any(|warning| warning["code"] == "job_never_skips");
        assert!(!never, "{warnings:#?}");
    }
}
