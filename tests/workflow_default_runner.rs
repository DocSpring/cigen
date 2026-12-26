//! A workflow's `runs_on` is the runner of each job that names none of its own, and it goes into
//! the hash of those jobs only. Moving it reruns them, a container job included (its container
//! moves with it), and no job that names its own runner, in mockci.

mod support;

use cigen_mockci::{Outcome, RunReport};
use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;
use support::plan_reasons::reason_of;
use support::planner::{green, run};
use support::skip::{WORKFLOW, push, simulator};
use support::validate::validate;

/// Each job and what it names: nothing, a container image, a runner label, its own `runs-on`.
const JOBS: [&str; 4] = ["plain", "boxed", "labelled", "own"];

fn config(runs_on: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    runs_on: {runs_on}\n    jobs:\n      \
         plain:\n        inputs: ['src/**']\n        steps:\n          - run: echo plain\n      \
         boxed:\n        image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
         - run: echo boxed\n      \
         labelled:\n        image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          \
         - run: echo labelled\n      \
         own:\n        inputs: ['src/**']\n        github:\n          runs-on: ubuntu-22.04\n        \
         steps:\n          - run: echo own\n"
    )
}

fn ran(report: &RunReport) -> Vec<&'static str> {
    JOBS.into_iter()
        .filter(|job| report.job(job).result == Outcome::Success)
        .collect()
}

fn generated(repo: &FixtureRepo) -> Value {
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    serde_yaml::from_str(&workflow).unwrap()
}

#[test]
fn the_jobs_without_a_runner_run_on_the_workflows() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config("ubuntu-24.04-arm"))
        .write("src/lib.txt", "x\n")
        .generate();
    let jobs = &generated(&repo)["jobs"];
    assert_eq!(jobs["plain"]["runs-on"], Value::from("ubuntu-24.04-arm"));
    assert!(jobs["plain"].get("container").is_none());
    assert_eq!(jobs["boxed"]["runs-on"], Value::from("ubuntu-24.04-arm"));
    assert_eq!(
        jobs["boxed"]["container"]["image"],
        Value::from("rust:latest")
    );
    assert_eq!(jobs["labelled"]["runs-on"], Value::from("ubuntu-latest"));
    assert_eq!(jobs["own"]["runs-on"], Value::from("ubuntu-22.04"));
    // cigen's own jobs keep theirs: the planner's is `planner: { runs_on }`.
    assert_eq!(jobs["cigen_plan"]["runs-on"], Value::from("ubuntu-latest"));
}

#[test]
fn moving_the_workflows_runner_reruns_only_the_jobs_on_it() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config("ubuntu-24.04"))
        .write("src/lib.txt", "x\n")
        .generate();
    let mut sim = simulator(&repo);
    let first = run(&mut sim, &push(&repo.commit("initial")));
    green(&first);
    assert_eq!(ran(&first), JOBS, "{first}");

    let again = run(&mut sim, &push(&repo.commit("nothing changed")));
    green(&again);
    assert_eq!(ran(&again), Vec::<&str>::new(), "{again}");

    repo.write(".cigen/config.yml", &config("ubuntu-24.04-arm"))
        .generate();
    let moved = run(&mut sim, &push(&repo.commit("move the default runner")));
    green(&moved);
    assert_eq!(ran(&moved), ["plain", "boxed"], "{moved}");
    for job in ["labelled", "own"] {
        assert_eq!(moved.job(job).result, Outcome::Skipped, "{job}\n{moved}");
    }
}

#[test]
fn a_runs_on_that_names_an_image_or_isnt_on_github_is_refused() {
    let (ok, errors) = validate(&config("rust:latest"));
    assert!(!ok);
    assert_eq!(errors.len(), 1, "{errors:?}");
    let (code, path, message) = &errors[0];
    assert_eq!(code, "invalid_workflow_runner");
    assert_eq!(path, "workflows.ci.runs_on");
    assert!(
        message.contains("looks like a container image"),
        "{message}"
    );
    assert!(message.contains("`image:`"), "{message}");

    let circleci = "provider: circleci\nworkflows:\n  ci:\n    runs_on: ubuntu-24.04\n    jobs:\n      \
                    build:\n        steps:\n          - run: echo build\n";
    let (ok, errors) = validate(circleci);
    assert!(!ok);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].0, "invalid_workflow_runner");
    assert!(
        errors[0].2.contains("only GitHub Actions uses"),
        "{errors:?}"
    );

    // An expression is a runner GitHub picks, and `runs-on` is respelt.
    assert!(validate(&config("'${{ vars.RUNNER }}'")).0);
    let (_, errors) = validate(&config("ubuntu-24.04").replace("runs_on:", "runs-on:"));
    assert!(
        errors[0].2.contains("did you mean `runs_on`?"),
        "{errors:?}"
    );
}

/// A cigen `matrix:` instance keeps what the job wrote: `image: ubuntu-latest` names its runner
/// in every instance, and so does `${{ matrix.os }}` when it resolves to that label. Only an
/// instance of a job without `image:` takes the workflow's runner.
#[test]
fn a_matrix_instance_keeps_the_runner_its_job_named() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    runs_on: ubuntu-24.04-arm\n    jobs:\n      \
         fixed:\n        image: ubuntu-latest\n        matrix:\n          shard: ['1', '2']\n        \
         steps:\n          - run: echo ${{ matrix.shard }}\n      \
         test:\n        image: ${{ matrix.os }}\n        matrix:\n          os: [ubuntu-latest, macos-15]\n        \
         steps:\n          - run: echo test\n      \
         plain:\n        matrix:\n          shard: ['1', '2']\n        \
         steps:\n          - run: echo ${{ matrix.shard }}\n",
    )
    .generate();
    let jobs = &generated(&repo)["jobs"];
    for (job, runner) in [
        ("fixed-1", "ubuntu-latest"),
        ("fixed-2", "ubuntu-latest"),
        ("test-ubuntu-latest", "ubuntu-latest"),
        ("test-macos-15", "macos-15"),
        ("plain-1", "ubuntu-24.04-arm"),
        ("plain-2", "ubuntu-24.04-arm"),
    ] {
        assert_eq!(jobs[job]["runs-on"], Value::from(runner), "{job}");
    }
}

/// GitHub runs containers only on Linux: a macOS or Windows `runs_on` that a container job
/// takes is refused, naming the job. A job with its own runner, or no container, is fine.
#[test]
fn a_container_job_cant_take_a_macos_or_windows_runner() {
    for runner in ["macos-15", "windows-latest"] {
        let (ok, errors) = validate(&config(runner));
        assert!(!ok, "{runner}");
        assert_eq!(errors.len(), 1, "{runner}: {errors:?}");
        let (code, path, message) = &errors[0];
        assert_eq!(code, "invalid_workflow_runner");
        assert_eq!(path, "workflows.ci.runs_on");
        assert!(message.contains("`boxed`"), "{message}");
        assert!(!message.contains("`plain`"), "{message}");
        assert!(message.contains("only on Linux"), "{message}");
    }
    let without_container = config("macos-15").replace("        image: rust:latest\n", "");
    assert!(validate(&without_container).0);
}

#[test]
fn circleci_ignores_runs_on_with_a_warning() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: [github, circleci]\nworkflows:\n  ci:\n    runs_on: ubuntu-24.04-arm\n    jobs:\n      \
         build:\n        steps:\n          - run: echo build\n",
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--format", "json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let warnings = report["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{report}");
    assert_eq!(warnings[0]["code"], "circleci_runs_on");
    assert!(
        warnings[0]["message"]
            .as_str()
            .unwrap()
            .contains("workflow `ci`")
    );
}

/// A `runs_on` that is an expression works as a job's own expression `runs-on`: a job that takes
/// it and states its platform with an architecture is planned, its hash covers what the expression resolves to, so a
/// new value for the variable reruns it, and a stated platform beside a literal `runs_on` is
/// refused (cigen can already tell it).
#[test]
fn an_expression_runs_on_with_a_stated_platform_reruns_when_it_moves() {
    let expression = "${{ fromJSON(vars.RUNNER || '\"ubuntu-latest\"') }}";
    let stated = |runs_on: &str| {
        format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    runs_on: {runs_on}\n    \
             jobs:\n      plain:\n        runner_platform: linux-x64\n        inputs: ['src/**']\n        \
             steps:\n          - run: echo plain\n"
        )
    };
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &stated(expression))
        .write("src/lib.txt", "x\n")
        .generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    green(&run(&mut sim, &push(&sha)));
    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert_eq!(again.job("plain").result, Outcome::Skipped, "{again}");

    sim.var("RUNNER", "\"ubuntu-24.04\"");
    let moved = run(&mut sim, &push(&sha));
    green(&moved);
    assert_eq!(moved.job("plain").result, Outcome::Success, "{moved}");

    let (ok, errors) = validate(&stated("ubuntu-24.04"));
    assert!(!ok);
    assert!(
        errors
            .iter()
            .any(|(_, _, message)| message.contains("cigen can tell")),
        "{errors:?}"
    );
}

/// A container job taking an expression `runs_on` runs its image on whatever runner the
/// expression picks: Linux, but on an architecture cigen can't tell. With `runner_platform:
/// linux-x64`, its hash covers what the expression resolves to, so a move to another label
/// reruns it. Without `runner_platform`, or with no architecture in it (STATUS known problem
/// 49), the planner leaves it out, as it does a job's own expression `runs-on`, and it checks
/// its own pass, under a key that names the runner's architecture. A job's own `github: { container }` under an expression
/// `runs-on` may state its platform too.
#[test]
fn a_container_job_on_an_expression_runner_never_reuses_another_archs_pass() {
    let expression = "${{ vars.RUNNER || 'ubuntu-latest' }}";
    let boxed = |stated: &str| {
        format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    runs_on: \"{expression}\"\n    \
             jobs:\n      boxed:\n        image: rust:latest\n{stated}        inputs: ['src/**']\n        \
             steps:\n          - run: echo boxed\n"
        )
    };
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &boxed("        runner_platform: linux-x64\n"),
    )
    .write("src/lib.txt", "x\n")
    .generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    green(&run(&mut sim, &push(&sha)));
    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert_eq!(again.job("boxed").result, Outcome::Skipped, "{again}");
    sim.var("RUNNER", "ubuntu-24.04");
    let moved = run(&mut sim, &push(&sha));
    green(&moved);
    assert_eq!(moved.job("boxed").result, Outcome::Success, "{moved}");

    for (stated, names) in [
        ("", "runner_platform"),
        ("        runner_platform: linux\n", "architecture"),
    ] {
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", &boxed(stated))
            .write("src/lib.txt", "x\n")
            .generate();
        let (verdict, reason) = reason_of(&repo, "boxed");
        assert_eq!(verdict, "runs", "{reason}");
        assert!(reason.contains(names), "{reason}");
    }

    let own = "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      boxed:\n        \
               runner_platform: linux\n        inputs: ['src/**']\n        github:\n          \
               runs-on: ${{ vars.RUNNER || 'ubuntu-latest' }}\n          container:\n            \
               image: rust:latest\n        steps:\n          - run: echo boxed\n";
    let (ok, errors) = validate(own);
    assert!(ok, "{errors:?}");
}

/// Without `runner_platform`, the jobs taking an expression `runs_on` are left out of the plan
/// and check their own pass, under a key that names the runner's OS and architecture: moving the
/// expression from an x64 runner to an arm64 one reruns them, a container job included.
#[test]
fn an_expression_runs_on_without_a_platform_reruns_on_another_arch() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    \
         runs_on: \"${{ vars.RUNNER || 'ubuntu-latest' }}\"\n    jobs:\n      \
         plain:\n        inputs: ['src/**']\n        steps:\n          - run: { name: Plain, command: echo plain }\n      \
         boxed:\n        image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
         - run: { name: Boxed, command: echo boxed }\n",
    )
    .write("src/lib.txt", "x\n")
    .generate();
    for job in ["plain", "boxed"] {
        assert_eq!(reason_of(&repo, job).0, "runs", "{job}");
    }
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    // Nothing is planned, so there's no gate: each job passes or skips in itself.
    let passed = |report: &RunReport| {
        for job in ["plain", "boxed"] {
            assert_eq!(report.job(job).result, Outcome::Success, "{job}\n{report}");
        }
    };
    passed(&run(&mut sim, &push(&sha)));
    let again = run(&mut sim, &push(&sha));
    passed(&again);
    let moved_jobs = |report: &RunReport| {
        [("plain", "Plain"), ("boxed", "Boxed")]
            .into_iter()
            .filter(|(job, step)| report.job(job).ran(step))
            .count()
    };
    assert_eq!(moved_jobs(&again), 0, "both skip in the job\n{again}");
    sim.var("RUNNER", "ubuntu-24.04-arm");
    let moved = run(&mut sim, &push(&sha));
    passed(&moved);
    assert_eq!(moved_jobs(&moved), 2, "both run on arm64\n{moved}");
}
