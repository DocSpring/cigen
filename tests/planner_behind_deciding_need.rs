//! Issue #272: under `skip: planner`, a planned job with no `if` of its own that needs a job
//! whose `if` decides for itself (`always()`, a planned `!cancelled()` downloader) ran after a
//! job further back failed, and the gate recorded its pass, which the next push reused. GitHub's
//! implicit `success()` covers every job a job waits for, directly or not, so under
//! `skip: in_job` it would have been skipped. The planner's condition must keep that rule.

mod support;

use cigen_mockci::{Outcome, RunReport};
use cigen_passstore::{PassStore, Scope};
use support::fixture_repo::FixtureRepo;
use support::pass_store::jobs_in;
use support::planner::break_planner;
use support::skip::{WORKFLOW, push, simulator};

/// `low` uploads, then fails when `src/check.sh` does; `mid` needs it and runs under `mid_if`
/// (`mid_extra` added); `report` needs only `mid` and reads `low`'s artifact.
fn config(top: &str, mid_if: &str, mid_extra: &str) -> String {
    format!(
        "provider: github\n{top}workflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         low:\n        image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
         - run: {{ name: Build, command: 'mkdir -p out && cp src/build.sh out/bin' }}\n          \
         - uses: actions/upload-artifact@v4\n            with: {{ name: bin, path: out }}\n          \
         - run: {{ name: Check, command: sh src/check.sh }}\n      \
         mid:\n        image: rust:latest\n        needs: [low]\n        inputs: ['mid/**']\n        \
         github:\n          if: {mid_if}\n        steps:\n{mid_extra}          \
         - run: {{ name: Mid, command: sh mid/mid.sh }}\n      \
         report:\n        image: rust:latest\n        needs: [mid]\n        inputs: ['report/**']\n        \
         steps:\n          \
         - uses: actions/download-artifact@v4\n            with: {{ name: bin, path: got/bin }}\n          \
         - run: {{ name: Report, command: sh report/report.sh }}\n"
    )
}

const DOWNLOAD: &str = "          - uses: actions/download-artifact@v4\n            with: { name: bin, path: mid/got }\n";

fn repo_with(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/build.sh", "echo building\n")
        .write("src/check.sh", "echo broken; exit 1\n")
        .write("mid/mid.sh", "echo mid\n")
        .write("report/report.sh", "cat got/bin/bin\n")
        .generate();
    repo
}

fn run(sim: &mut cigen_mockci::Simulator, sha: &str) -> RunReport {
    let report = sim.run(WORKFLOW, &push(sha)).expect("run the workflow");
    assert!(report.triggered, "{report}");
    report
}

/// `mid` left out with `always()`, and `mid` a planned `!cancelled()` downloader.
const MIDS: [(&str, &str); 2] = [("always()", ""), ("'!cancelled()'", DOWNLOAD)];

#[test]
fn a_job_behind_a_deciding_need_skips_when_a_job_further_back_failed() {
    for (mid_if, mid_extra) in MIDS {
        let repo = repo_with(&config("", mid_if, mid_extra));
        let mut sim = simulator(&repo);
        let sha = repo.commit("a failing low");
        for attempt in 1..=2 {
            let failed = run(&mut sim, &sha);
            assert_eq!(
                failed.job("low").result,
                Outcome::Failure,
                "{mid_if}: {failed}"
            );
            assert_eq!(
                failed.job("mid").result,
                Outcome::Success,
                "{mid_if}: {failed}"
            );
            assert_eq!(
                failed.job("report").result,
                Outcome::Skipped,
                "{mid_if}, run {attempt}: report ran after low failed: {failed}"
            );
            assert_eq!(
                failed.job("cigen_gate").result,
                Outcome::Failure,
                "{failed}"
            );
        }

        // Fixed, everything runs, and the next push skips all three.
        repo.write("src/check.sh", "echo fine\n");
        let sha = repo.commit("fix low");
        let fixed = run(&mut sim, &sha);
        assert_eq!(fixed.job("cigen_gate").result, Outcome::Success, "{fixed}");
        assert_eq!(fixed.job("report").result, Outcome::Success, "{fixed}");
        if mid_if == "always()" {
            // A downloader behind a left-out job that checks its own pass never records, and the
            // next push then plan-skips `low` and runs `report` without its artifact: #284 fixes
            // that, which isn't this check's.
            continue;
        }
        let again = run(&mut sim, &sha);
        assert_eq!(again.job("cigen_gate").result, Outcome::Success, "{again}");
        assert_eq!(again.job("report").result, Outcome::Skipped, "{again}");
    }
}

/// With a pass store, `report` is never recorded on the failed run.
#[test]
fn the_gate_records_nothing_for_it_after_the_failure() {
    for (mid_if, mid_extra) in MIDS {
        let store = PassStore::start().expect("start the pass store");
        store.set_default_branch(42, "main");
        let top = format!("pass_store:\n  url: {}\n", store.url());
        let repo = repo_with(&config(&top, mid_if, mid_extra));
        let mut sim = simulator(&repo);
        sim.repository_ids(42, 7);
        sim.oidc_provider(store.oidc());
        let sha = repo.commit("a failing low");
        let failed = run(&mut sim, &sha);
        assert_eq!(failed.job("low").result, Outcome::Failure, "{failed}");
        let stored = jobs_in(&store, &Scope::Trusted);
        assert!(
            !stored.contains(&"report".to_string()),
            "{mid_if}: {stored:?}"
        );
    }
}

/// `b` is plan-skipped (its inputs and `a`'s hash are the same as the last green run) while `a`
/// runs, made to by `c`, and fails: `a`'s script reads `c/broken`, which isn't one of its
/// inputs. `b`'s clause accepts its plan's `skip`, so only `report` waiting for `a` itself sees
/// the failure.
#[test]
fn a_failure_behind_a_plan_skipped_job_still_skips_the_job() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         a:\n        image: rust:latest\n        inputs: ['a/**']\n        steps:\n          \
         - run: { name: A, command: sh a/check.sh }\n      \
         b:\n        image: rust:latest\n        needs: [a]\n        inputs: ['b/**']\n        steps:\n          \
         - run: { name: B, command: 'echo b' }\n      \
         c:\n        image: rust:latest\n        needs: [a]\n        inputs: ['c/**']\n        steps:\n          \
         - run: { name: C, command: 'echo c' }\n      \
         mid:\n        image: rust:latest\n        needs: [b]\n        github:\n          if: always()\n        steps:\n          \
         - run: { name: Mid, command: 'echo mid' }\n      \
         report:\n        image: rust:latest\n        needs: [mid]\n        inputs: ['report/**']\n        steps:\n          \
         - run: { name: Report, command: sh report/report.sh }\n",
    )
    .write("a/a.txt", "a\n")
    .write("a/check.sh", "test ! -f c/broken\n")
    .write("b/b.txt", "b\n")
    .write("c/c.txt", "c\n")
    .write("report/report.sh", "echo report\n")
    .generate();
    let mut sim = simulator(&repo);
    let green = run(&mut sim, &repo.commit("green"));
    assert_eq!(green.job("cigen_gate").result, Outcome::Success, "{green}");

    repo.write("c/broken", "x\n")
        .write("report/report.sh", "echo report again\n");
    let failed = run(&mut sim, &repo.commit("a fails, b plan-skipped"));
    assert_eq!(failed.job("a").result, Outcome::Failure, "{failed}");
    assert_eq!(failed.job("b").result, Outcome::Skipped, "{failed}");
    assert_eq!(failed.job("mid").result, Outcome::Success, "{failed}");
    assert_eq!(
        failed.job("report").result,
        Outcome::Skipped,
        "report ran after a failed behind a plan-skipped b: {failed}"
    );
}

/// Many jobs feeding an `always()` job with deploys after it: one check job waits for every job
/// behind the `always()` job, so each deploy's `needs` and `if` stay short however many there
/// are (#281 review: a clause per job put a config that generates on main over the workflow
/// size limit).
#[test]
fn a_wide_deciding_need_keeps_the_conditions_after_it_short() {
    const WIDE: usize = 46;
    let job = |name: &str, needs: &[String], own_if: Option<&str>| {
        let mut text =
            format!("      {name}:\n        image: rust:latest\n        inputs: ['{name}/**']\n");
        if !needs.is_empty() {
            text.push_str(&format!("        needs: [{}]\n", needs.join(", ")));
        }
        if let Some(own_if) = own_if {
            text.push_str(&format!("        github:\n          if: {own_if}\n"));
        }
        text.push_str(&format!(
            "        steps:\n          - run: {{ name: Work, command: 'echo {name}' }}\n"
        ));
        text
    };
    let mut config =
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n".to_string();
    for i in 0..WIDE {
        config.push_str(&job(&format!("build{i}"), &[], None));
        config.push_str(&job(&format!("test{i}"), &[format!("build{i}")], None));
        config.push_str(&job(&format!("int{i}"), &[format!("test{i}")], None));
    }
    let ints: Vec<String> = (0..WIDE).map(|i| format!("int{i}")).collect();
    config.push_str(&job("all_green", &ints, Some("always()")));
    for i in 0..5 {
        config.push_str(&job(
            &format!("deploy{i}"),
            &["all_green".to_string()],
            None,
        ));
    }
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config);
    repo.try_generate().expect("generate");
    let workflow: serde_yaml::Value = serde_yaml::from_str(
        &std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap(),
    )
    .unwrap();
    let check = &workflow["jobs"]["cigen_behind_all_green"];
    assert_eq!(check["needs"].as_sequence().unwrap().len(), 3 * WIDE);
    for i in 0..5 {
        let deploy = &workflow["jobs"][format!("deploy{i}").as_str()];
        // `all_green`, the check of the jobs behind it, and the planner.
        let needs: Vec<&str> = deploy["needs"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|need| need.as_str().unwrap())
            .collect();
        assert_eq!(
            needs,
            ["all_green", "cigen_behind_all_green", "cigen_plan"],
            "deploy{i}"
        );
        let condition = deploy["if"].as_str().unwrap();
        assert!(
            condition.len() < 600,
            "deploy{i}: {} characters: {condition}",
            condition.len()
        );
    }
}

/// A planner that crashes or times out runs every job, and the gate judges them (`gate.rs`). The
/// check of the jobs behind a deciding need mustn't read the planner: with `low` fine, `report`
/// and the unplanned `deploy` after it run; with `low` failing, `report` still skips.
#[test]
fn a_failed_planner_still_runs_the_jobs_behind_a_deciding_need() {
    let deploy = "      deploy:\n        image: rust:latest\n        needs: [report]\n        steps:\n          \
                  - run: { name: Deploy, command: 'echo deploy' }\n";
    for broken in [false, true] {
        let repo = repo_with(&(config("", "always()", "") + deploy));
        repo.write(
            "src/check.sh",
            if broken {
                "echo broken; exit 1\n"
            } else {
                "echo fine\n"
            },
        );
        let mut sim = simulator(&repo);
        repo.commit("initial");
        let sha = break_planner(
            &repo,
            "        cigen plan --github-hashes",
            "        exit 3\n        cigen plan --github-hashes",
        );
        let run = run(&mut sim, &sha);
        assert_eq!(run.job("cigen_plan").result, Outcome::Failure, "{run}");
        let (report, gate) = if broken {
            (Outcome::Skipped, Outcome::Failure)
        } else {
            (Outcome::Success, Outcome::Success)
        };
        assert_eq!(
            run.job("report").result,
            report,
            "low broken: {broken}: {run}"
        );
        assert_eq!(
            run.job("deploy").result,
            report,
            "low broken: {broken}: {run}"
        );
        assert_eq!(run.job("cigen_gate").result, gate, "{run}");
    }
}
