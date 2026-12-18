//! #918: on CircleCI, bash has read `$BASH_ENV` before a run step's first command, so a step
//! that starts with `source $BASH_ENV` reads like one without it. The job skips on an unrelated
//! commit and runs when a file it reads changes. Anywhere else in the step, or in another shell,
//! the line is read as it stands: sourcing a script cigen doesn't read is refused.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

/// A CircleCI job `test` whose one step runs `command` (a YAML block, indented), with `src/**`
/// as inputs; `shell` lines go beside the command.
fn repo(command: &str, shell: &str) -> FixtureRepo {
    let indented: String = command
        .lines()
        .map(|line| format!("                {line}\n"))
        .collect();
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: cimg/base:current\n        \
             inputs: ['src/**']\n        steps:\n          - run:\n              name: Run tests\n{shell}              \
             command: |\n{indented}"
        ),
    )
    .write("src/test.sh", "echo testing\n")
    .write("README.md", "readme\n");
    repo
}

fn run_green(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let report = sim.run_circleci(&event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    report
}

#[test]
fn a_first_command_that_sources_bash_env_again_reads_as_nothing() {
    for first in [
        "source $BASH_ENV",
        "source \"$BASH_ENV\"",
        ". $BASH_ENV",
        "# load the environment\n. \"$BASH_ENV\"",
    ] {
        let repo = repo(&format!("{first}\nsh src/test.sh"), "");
        repo.generate();
        let mut sim = Simulator::new(repo.path()).expect("start mockci");
        sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
        sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
        let sha = repo.commit("initial");
        assert!(run_green(&mut sim, &sha).ran("test"), "{first}");

        repo.write("README.md", "changed\n");
        let sha = repo.commit("an unrelated change");
        let report = run_green(&mut sim, &sha);
        assert!(
            !report.ran("test"),
            "{first}: nothing it reads changed\n{report}"
        );

        repo.write("src/test.sh", "echo testing again\n");
        let sha = repo.commit("change what it runs");
        let report = run_green(&mut sim, &sha);
        assert!(report.ran("test"), "{first}: src/test.sh changed\n{report}");
    }
}

#[test]
fn a_bash_env_read_anywhere_else_is_still_refused() {
    for (command, shell) in [
        // After another command, the step may have written to it.
        ("echo hi\nsource $BASH_ENV\nsh src/test.sh", ""),
        ("source $BASH_ENV && sh src/test.sh", ""),
        ("source ${BASH_ENV}\nsh src/test.sh", ""),
        // sh doesn't read `$BASH_ENV` itself.
        (
            ". $BASH_ENV\nsh src/test.sh",
            "              shell: /bin/sh -eo pipefail\n",
        ),
    ] {
        let error = repo(command, shell).try_generate().expect_err(command);
        assert!(support::says_refused(&error), "{command}\n{error}");
    }
}

/// A job whose `circleci:` block sets its own `shell` or `executor` may not run bash.
#[test]
fn a_job_with_its_own_shell_reads_the_line_as_it_stands() {
    for block in [
        "        circleci:\n          shell: /bin/sh -eo pipefail\n",
        "        circleci:\n          executor: other\n",
    ] {
        let repo = repo("source $BASH_ENV\nsh src/test.sh", "");
        let config = std::fs::read_to_string(repo.path().join(".cigen/config.yml")).unwrap();
        let config = config.replace("        inputs:", &format!("{block}        inputs:"));
        repo.write(".cigen/config.yml", &config);
        let error = repo.try_generate().expect_err(block);
        assert!(support::says_refused(&error), "{block}\n{error}");
    }
}

/// A CircleCI job `test` with `src/**` as inputs and `steps` (YAML list items, indented under
/// `steps:`), after `extra` job keys.
fn steps_repo(extra: &str, steps: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: cimg/base:current\n{extra}        \
             inputs: ['src/**']\n        steps:\n{steps}"
        ),
    )
    .write("src/test.sh", "echo testing\n");
    repo
}

/// The later step that reads `$BASH_ENV` again first.
const REREAD: &str = "          - run:\n              name: Run tests\n              command: |\n                \
                      source $BASH_ENV\n                sh src/test.sh\n";

/// An earlier step cigen read writes only `export` lines, which read the same sourced twice.
#[test]
fn a_reread_after_an_export_cigen_read_reads_as_nothing() {
    let earlier = "          - run: echo 'export GREETING=hi' >> \"$BASH_ENV\"\n";
    let repo = steps_repo("", &format!("{earlier}{REREAD}"));
    repo.try_generate().expect("the reread reads as nothing");
}

/// A trusted step may write anything to `$BASH_ENV` (`cd sub`): sourcing it again may move.
#[test]
fn a_reread_after_a_trusted_write_is_read_as_it_stands() {
    for write in ["echo 'cd sub' >> $BASH_ENV", "sh scripts/write-env.sh"] {
        let earlier = format!(
            "          - run:\n              name: Configure\n              command: {write}\n            \
             trust_inputs: writes the environment\n"
        );
        let repo = steps_repo("", &format!("{earlier}{REREAD}"));
        repo.write("scripts/write-env.sh", "echo 'cd sub' >> \"$BASH_ENV\"\n");
        let error = repo.try_generate().expect_err(write);
        assert!(support::says_refused(&error), "{write}\n{error}");
        assert!(
            error.contains("Run tests"),
            "{write}: the reread step\n{error}"
        );
    }
}

/// In a job that isn't strict, an earlier step's write isn't read either: the later step is read
/// as sourcing a script, so the job hashes every file.
#[test]
fn a_reread_after_a_write_in_a_lenient_job_hashes_every_file() {
    let earlier = "          - run: echo 'cd sub' >> $BASH_ENV\n";
    let repo = steps_repo(
        "        strict_inputs: false\n",
        &format!("{earlier}{REREAD}"),
    );
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
    assert!(
        said.contains("sources a script or runs `eval`: step 1 `Run tests`"),
        "{said}"
    );
}
