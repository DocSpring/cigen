use super::*;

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

fn hashes(jobs: &[JobDefinition]) -> BTreeMap<String, Hashed> {
    jobs.iter()
        .map(|job| (job.id.clone(), Ok(format!("h{}", job.id))))
        .collect()
}

fn plan(jobs: &[JobDefinition]) -> BTreeMap<String, JobPlan> {
    plan_with(jobs, &hashes(jobs))
}

fn plan_with(
    jobs: &[JobDefinition],
    hashes: &BTreeMap<String, Hashed>,
) -> BTreeMap<String, JobPlan> {
    plan_workflow("ci", jobs, None, hashes, false)
        .unwrap()
        .jobs
        .into_iter()
        .map(|job| (job.id.clone(), job))
        .collect()
}

#[test]
fn a_planned_job_looks_up_its_key_and_runs_if_a_job_that_needs_it_does() {
    let plan = plan(&[job("build", &[]), job("test", &["build"])]);
    assert_eq!(plan["build"].verdict, Verdict::LooksUp);
    assert_eq!(plan["build"].key.as_deref(), Some("cigen/1/0/build/hbuild"));
    assert_eq!(plan["build"].runs_if, ["test"]);
    assert_eq!(plan["test"].verdict, Verdict::LooksUp);
    assert!(plan["test"].runs_if.is_empty());
}

#[test]
fn a_job_that_always_runs_runs_everything_it_needs_through_other_jobs() {
    let mut notify = job("notify", &["test"]);
    notify.skip_flow = false;
    let jobs = [
        job("build", &[]),
        job("test", &["build"]),
        job("docs", &[]),
        notify,
    ];
    let plan = plan(&jobs);
    assert_eq!(plan["notify"].verdict, Verdict::Runs);
    assert_eq!(plan["notify"].reason, "it has no inputs to check");
    assert_eq!(plan["test"].verdict, Verdict::Runs);
    assert_eq!(plan["build"].verdict, Verdict::Runs);
    assert_eq!(plan["build"].reason, "`test` needs it and runs");
    assert_eq!(plan["docs"].verdict, Verdict::LooksUp);
}

#[test]
fn a_job_that_cant_hash_runs_and_so_does_what_it_needs() {
    let jobs = [job("build", &[]), job("test", &["build"])];
    let mut hashes = hashes(&jobs);
    hashes.insert(
        "test".into(),
        Err("a pipeline value it uses is missing".into()),
    );
    let plan = plan_with(&jobs, &hashes);
    assert_eq!(plan["test"].verdict, Verdict::Runs);
    assert_eq!(
        plan["test"].reason,
        "cigen can't hash it, so it runs: a pipeline value it uses is missing"
    );
    assert_eq!(plan["test"].key, None);
    assert_eq!(plan["build"].verdict, Verdict::Runs);
}

#[test]
fn a_job_that_decides_itself_doesnt_run_its_needs() {
    let mut alert = job("alert", &["build"]);
    alert.extra.insert("if".into(), "failure()".into());
    let plan = plan(&[job("build", &[]), alert]);
    assert_eq!(plan["alert"].verdict, Verdict::DecidesItself);
    assert_eq!(plan["build"].verdict, Verdict::LooksUp);
    // It isn't planned, so it doesn't count among the jobs that might run `build`.
    assert!(plan["build"].runs_if.is_empty());
}

/// A planned job that needs a job whose own `if` decides for itself runs what that job needs:
/// it may read what they made, through it (`decide::running`).
#[test]
fn a_planned_job_runs_the_needs_of_a_job_that_decides_itself() {
    let mut mid = job("mid", &["low"]);
    mid.extra.insert("if".into(), "always()".into());
    let jobs = [job("low", &[]), mid, job("report", &["mid"])];
    let plan = plan(&jobs);
    assert_eq!(plan["mid"].verdict, Verdict::DecidesItself);
    assert_eq!(plan["low"].verdict, Verdict::LooksUp);
    assert_eq!(plan["low"].runs_if, ["report"]);
    // A job that always runs and needs `mid` runs `low` whatever its pass.
    let mut notify = job("notify", &["mid"]);
    notify.skip_flow = false;
    let mut jobs = jobs.to_vec();
    jobs.push(notify);
    let plan = plan_with(&jobs, &hashes(&jobs));
    assert_eq!(plan["low"].verdict, Verdict::Runs);
    assert_eq!(plan["low"].reason, "`mid` needs it and runs");
}

/// A job that runs only when something failed never runs on a green run, so a job that always
/// runs and needs it doesn't run what it needs.
#[test]
fn a_failure_job_runs_nothing_it_needs() {
    let mut notify = job("notify", &["build"]);
    notify.extra.insert("if".into(), "failure()".into());
    let mut always = job("always", &["notify"]);
    always.skip_flow = false;
    let jobs = [job("build", &[]), notify, always];
    let plan = plan_with(&jobs, &hashes(&jobs));
    assert_eq!(plan["notify"].verdict, Verdict::DecidesItself);
    assert_eq!(
        plan["build"].verdict,
        Verdict::LooksUp,
        "{}",
        plan["build"].reason
    );
    assert!(
        plan["build"].runs_if.is_empty(),
        "{:?}",
        plan["build"].runs_if
    );
}

#[test]
fn an_in_job_job_checks_its_own_key_once_it_starts() {
    let mut own = job("own", &[]);
    own.skip_mode = "in_job".into();
    let mut bare = job("bare", &[]);
    bare.skip_mode = "in_job".into();
    bare.skip_flow = false;
    let plan = plan(&[own, bare]);
    assert_eq!(plan["own"].verdict, Verdict::Runs);
    assert_eq!(
        plan["own"].key.as_deref(),
        Some("job-skip-<runner.os>-<runner.arch>-own-hown")
    );
    assert!(
        plan["own"].reason.starts_with("`skip: in_job`: it starts"),
        "{}",
        plan["own"].reason
    );
    assert_eq!(plan["bare"].key, None);
    assert_eq!(plan["bare"].reason, "it has no inputs to check");
}

#[test]
fn the_install_job_runs_and_every_job_waits_for_it() {
    let jobs = [job("build_cigen", &[]), job("test", &[])];
    let plan = plan_workflow("ci", &jobs, Some("build_cigen"), &hashes(&jobs), false).unwrap();
    let test = plan.jobs.iter().find(|job| job.id == "test").unwrap();
    assert_eq!(test.needs, ["build_cigen"]);
    let install = plan
        .jobs
        .iter()
        .find(|job| job.id == "build_cigen")
        .unwrap();
    assert_eq!(install.verdict, Verdict::Runs);
    assert_eq!(install.reason, "it builds the cigen the planner runs");
}

#[test]
fn jobs_come_after_the_jobs_they_need() {
    let jobs = [
        job("a_deploy", &["m_test"]),
        job("m_test", &["z_build"]),
        job("z_build", &[]),
    ];
    let plan = plan_workflow("ci", &jobs, None, &hashes(&jobs), false).unwrap();
    let order: Vec<&str> = plan.jobs.iter().map(|job| job.id.as_str()).collect();
    assert_eq!(order, ["z_build", "m_test", "a_deploy"]);
    assert!(plan.planner);
}

#[test]
fn a_workflow_with_nothing_planned_has_no_planner() {
    let mut lint = job("lint", &[]);
    lint.skip_flow = false;
    let plan = plan_workflow("ci", &[lint], None, &BTreeMap::new(), false).unwrap();
    assert!(!plan.planner);
}

/// A job with inputs whose need, directly or through another job, has none: the reason names
/// that job, and the need it's reached through.
#[test]
fn a_job_whose_need_has_no_inputs_says_which() {
    let inputs = |mut job: JobDefinition, skip_flow: bool| {
        job.source_files = vec!["src/**".into()];
        job.skip_flow = skip_flow;
        job
    };
    let mut floating = job("floating", &[]);
    floating.skip_flow = false;
    let jobs = [
        floating,
        inputs(job("middle", &["floating"]), false),
        inputs(job("test", &["middle"]), false),
    ];
    let plan = plan(&jobs);
    assert_eq!(
        plan["middle"].reason,
        "`floating`, which it needs, has no inputs, so it runs on every commit, and what this job uses can change on any commit"
    );
    assert_eq!(
        plan["test"].reason,
        "`floating`, which it needs through `middle`, has no inputs, so it runs on every commit, and what this job uses can change on any commit"
    );
}
