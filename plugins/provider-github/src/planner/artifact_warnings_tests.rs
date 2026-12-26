//! Which jobs `cigen generate` warns about when `artifacts:` hands nothing on.
use super::super::Planning;
use cigen::plugin::protocol::JobDefinition;

fn job(id: &str, needs: &[&str]) -> JobDefinition {
    JobDefinition {
        id: id.into(),
        config_id: id.into(),
        skip_mode: "planner".into(),
        skip_flow: true,
        needs: needs.iter().map(|need| need.to_string()).collect(),
        ..JobDefinition::default()
    }
}

fn messages(jobs: &[JobDefinition]) -> Vec<String> {
    Planning::new(jobs, None, "cigen_gate".into())
        .unwrap()
        .unwrap()
        .artifact_warnings("ci")
        .into_iter()
        .map(|warning| {
            assert_eq!(warning.code, super::CODE);
            warning.message
        })
        .collect()
}

fn build_and_test() -> Vec<JobDefinition> {
    let mut build = job("build", &[]);
    build.artifacts = vec!["dist".into()];
    vec![build, job("test", &["build"])]
}

#[test]
fn outputs_that_reach_their_job_warn_about_nothing() {
    assert!(messages(&build_and_test()).is_empty());
}

#[test]
fn a_producer_in_a_container_hands_its_outputs_to_no_job() {
    let mut jobs = build_and_test();
    jobs[0].image = "rust:latest".into();
    let messages = messages(&jobs);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        messages[0].starts_with("job `build` lists `artifacts:`, but it doesn't run on a Linux runner outside a container, so cigen hands its outputs to no job"),
        "{messages:?}"
    );
}

#[test]
fn a_job_in_a_container_takes_no_outputs() {
    let mut jobs = build_and_test();
    jobs[1].image = "rust:latest".into();
    let messages = messages(&jobs);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        messages[0].starts_with("job `test` needs `build`, which lists `artifacts:`, but it doesn't run outside a container on a Linux runner or a GitHub-hosted Windows or macOS one, so it runs without `build`'s outputs"),
        "{messages:?}"
    );
}

/// A GitHub-hosted Windows or macOS job takes a Linux producer's outputs; a self-hosted one,
/// whose folders and tools are its owner's, doesn't.
#[test]
fn hosted_windows_and_macos_jobs_take_outputs_and_self_hosted_ones_dont() {
    for (runs_on, takes) in [
        ("windows-latest", true),
        ("windows-2022", true),
        ("macos-latest", true),
        ("macos-15-intel", true),
        ("[self-hosted, windows]", false),
        ("[self-hosted, macOS]", false),
        ("{group: windows-big}", false),
    ] {
        let mut jobs = build_and_test();
        jobs[1].extra.insert("runs-on".into(), runs_on.into());
        let messages = messages(&jobs);
        assert_eq!(messages.is_empty(), takes, "{runs_on}: {messages:?}");
    }
}

#[test]
fn a_job_whose_if_decides_for_itself_takes_no_outputs() {
    let mut jobs = build_and_test();
    jobs[1].extra.insert("if".into(), "always()".into());
    let messages = messages(&jobs);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        messages[0].contains(
            "job `test` needs `build`, which lists `artifacts:`, but its `if` decides for itself"
        ),
        "{messages:?}"
    );
}

/// A Windows or macOS job reads a producer's entry where a GitHub-hosted Linux runner's layout
/// puts it, so a producer on any other Linux runner (self-hosted, a group, an expression) runs
/// whenever the job does, and `cigen generate` says why.
#[test]
fn a_windows_or_macos_job_takes_outputs_only_from_a_hosted_linux_producer() {
    for consumer in ["windows-latest", "macos-15"] {
        for (producer, takes) in [
            ("ubuntu-latest", true),
            ("ubuntu-24.04-arm", true),
            ("[self-hosted, linux, X64]", false),
            ("{group: linux-big, labels: [linux, x64]}", false),
            ("${{ vars.RUNNER }}", false),
        ] {
            let mut jobs = build_and_test();
            jobs[0].extra.insert("runs-on".into(), producer.into());
            jobs[1].extra.insert("runs-on".into(), consumer.into());
            jobs[1].restores = vec!["build".into()];
            let planning = Planning::new(&jobs, None, "cigen_gate".into())
                .unwrap()
                .unwrap();
            let messages = messages(&jobs);
            if takes {
                assert!(messages.is_empty(), "{producer} → {consumer}: {messages:?}");
                assert_eq!(
                    planning.restored(&jobs[1]).len(),
                    1,
                    "{producer} → {consumer}"
                );
                continue;
            }
            // The job never restores the entry, so the producer runs whenever it does.
            assert!(
                planning.restored(&jobs[1]).is_empty(),
                "{producer} → {consumer}"
            );
            // A producer cigen can't see the runner of may save no record at all: then the
            // warning is about the producer instead.
            if !planning.saves_own_record("build") {
                continue;
            }
            // It still takes the run artifact.
            assert_eq!(
                planning.receives(&jobs[1]).len(),
                1,
                "{producer} → {consumer}"
            );
            assert_eq!(
                planning.receives(&jobs[1]).len(),
                1,
                "{producer} → {consumer}"
            );
            assert_eq!(messages.len(), 1, "{producer} → {consumer}: {messages:?}");
            assert!(
                messages[0].contains("runs on Windows or macOS, where a skipped producer's cache entry lands where the job reads it only from a GitHub-hosted Linux runner"),
                "{messages:?}"
            );
        }
        // A Linux job still takes a self-hosted producer's outputs.
        let mut jobs = build_and_test();
        jobs[0]
            .extra
            .insert("runs-on".into(), "[self-hosted, linux, X64]".into());
        jobs[1].restores = vec!["build".into()];
        assert!(messages(&jobs).is_empty(), "{consumer}");
    }
}
