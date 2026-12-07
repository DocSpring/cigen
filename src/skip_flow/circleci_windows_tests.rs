use super::super::{AlwaysRuns, skip_flow};
use super::circleci_windows_jobs;
use crate::schema::{CigenConfig, Job};

fn job(circleci: &str, needs: &[&str]) -> Job {
    let mut job: Job = serde_yaml::from_str("image: ubuntu-latest").expect("a job");
    job.inputs = vec!["src/**".into()].into();
    job.needs = needs.iter().map(|need| need.to_string()).collect();
    if !circleci.is_empty() {
        job.circleci = Some(serde_yaml::from_str(circleci).expect("a circleci block"));
    }
    job
}

fn config(top: &str, jobs: Vec<(&str, Job)>) -> CigenConfig {
    CigenConfig {
        providers: vec!["circleci".into(), "github".into()],
        jobs: jobs.into_iter().map(|(id, job)| (id.into(), job)).collect(),
        circleci: (!top.is_empty()).then(|| serde_yaml::from_str(top).expect("a top block")),
        ..CigenConfig::default()
    }
}

const ORBS: &str = "orbs:\n  win: circleci/windows@5.1\n  node: circleci/node@7.1\n\
                    executors:\n  winbox:\n    machine:\n      image: windows-server-2022-gui:current\n    \
                    resource_class: windows.medium\n  \
                    paramed:\n    machine:\n      image: << parameters.image >>\n  linuxbox:\n    docker:\n      - image: cimg/base:current\n";

#[test]
fn a_windows_executor_gets_no_skip_flow_on_circleci() {
    let windows = [
        "resource_class: windows.medium",
        "machine:\n  image: windows-server-2022-gui:current",
        "machine: true\nresource_class: Windows.Large",
        "executor: win/default",
        "executor:\n  name: win/server-2022\n  shell: bash.exe",
        "executor: winbox",
        // A value cigen can't know may be Windows.
        "executor: << pipeline.parameters.executor >>",
        "executor:\n  name: << pipeline.parameters.executor >>",
        "executor: win/<< parameters.flavour >>",
        "resource_class: << pipeline.parameters.class >>",
        "machine:\n  image: << pipeline.parameters.image >>",
        "executor: paramed",
    ];
    for block in windows {
        let config = config(ORBS, vec![("build", job(block, &[]))]);
        assert_eq!(
            skip_flow(&config, "build", "circleci"),
            Err(AlwaysRuns::CircleciWindows),
            "{block}"
        );
        // GitHub never reads the `circleci:` block, and hashes a Windows job on Windows.
        assert_eq!(skip_flow(&config, "build", "github"), Ok(()), "{block}");
    }
}

#[test]
fn other_executors_keep_their_skip_flow() {
    let others = [
        "",
        "resource_class: large",
        "machine:\n  image: ubuntu-2404:current",
        "executor: node/default",
        "executor: linuxbox",
        "executor: unknown/thing",
        // A self-hosted runner can be Windows, but counts as Linux (a documented limit).
        "resource_class: my-namespace/my-runners",
        "machine: true\nresource_class: my-namespace/windows-boxes",
    ];
    for block in others {
        let config = config(ORBS, vec![("build", job(block, &[]))]);
        assert_eq!(skip_flow(&config, "build", "circleci"), Ok(()), "{block}");
    }
    // An orb alias that names Windows but isn't the Windows orb.
    let config = config(
        "orbs:\n  win: example/linux-tools@1.0\n",
        vec![("build", job("executor: win/default", &[]))],
    );
    assert_eq!(skip_flow(&config, "build", "circleci"), Ok(()));
}

/// A job that needs a Windows job reads what it made, whose hash missed a line-ending change: it
/// can't skip either, and the warning counts it.
#[test]
fn the_jobs_behind_a_windows_job_cant_skip_either() {
    let config = config(
        ORBS,
        vec![
            ("build", job("resource_class: windows.medium", &[])),
            ("test", job("", &["build"])),
            ("deploy", job("", &["test"])),
            ("lint", job("", &[])),
        ],
    );
    for dependent in ["test", "deploy"] {
        assert_eq!(
            skip_flow(&config, dependent, "circleci"),
            Err(AlwaysRuns::NeedAlwaysRuns)
        );
    }
    assert_eq!(skip_flow(&config, "lint", "circleci"), Ok(()));
    assert_eq!(
        circleci_windows_jobs(&config),
        [("build".to_string(), 2)].into()
    );
}
