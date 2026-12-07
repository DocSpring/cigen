use super::{AlwaysRuns, skip_flow};
use crate::schema::{CigenConfig, CigenInstall, Job, JobMatrix};
use std::collections::BTreeMap;

fn job(inputs: &[&str]) -> Job {
    let mut job: Job = serde_yaml::from_str("image: ubuntu-latest").expect("a job");
    job.inputs = inputs
        .iter()
        .map(|input| input.to_string())
        .collect::<Vec<_>>()
        .into();
    job
}

fn config(jobs: Vec<(&str, Job)>) -> CigenConfig {
    CigenConfig {
        providers: vec!["github".into()],
        jobs: jobs.into_iter().map(|(id, job)| (id.into(), job)).collect(),
        ..CigenConfig::default()
    }
}

#[test]
fn a_github_job_with_inputs_gets_one() {
    let config = config(vec![("test", job(&["src/**"]))]);
    assert_eq!(skip_flow(&config, "test", "github"), Ok(()));
}

#[test]
fn github_and_circleci_generate_one() {
    let config = config(vec![("test", job(&["src/**"]))]);
    assert_eq!(skip_flow(&config, "test", "circleci"), Ok(()));
    assert_eq!(
        skip_flow(&config, "test", "gitlab"),
        Err(AlwaysRuns::UnsupportedProvider)
    );
}

#[test]
fn a_job_with_no_inputs_always_runs() {
    let config = config(vec![("audit", job(&[]))]);
    assert_eq!(
        skip_flow(&config, "audit", "github"),
        Err(AlwaysRuns::NoInputs)
    );
}

#[test]
fn a_job_that_calls_a_reusable_workflow_always_runs() {
    let mut caller = job(&[]);
    caller.github = Some(serde_yaml::from_str("uses: ./.github/workflows/fuzz.yml").unwrap());
    let config = config(vec![("fuzzing", caller)]);
    assert_eq!(
        skip_flow(&config, "fuzzing", "github"),
        Err(AlwaysRuns::ReusableCaller)
    );
}

#[test]
fn the_install_job_always_runs() {
    let mut config = config(vec![("build_cigen", job(&["src/**"]))]);
    config.cigen_install = CigenInstall::Job("build_cigen".into());
    assert_eq!(
        skip_flow(&config, "build_cigen", "github"),
        Err(AlwaysRuns::InstallBuilder)
    );
}

#[test]
fn a_cigen_matrix_job_skips_as_written_and_expanded() {
    let mut matrix = job(&["src/**"]);
    matrix.matrix = Some(JobMatrix::Dimensions(BTreeMap::from([(
        "rust".to_string(),
        vec!["stable".into()],
    )])));
    let mut instance = job(&["src/**"]);
    instance.matrix_entry = BTreeMap::from([("rust".to_string(), "stable".to_string())]);
    let config = config(vec![("test", matrix), ("test-stable", instance)]);
    for id in ["test", "test-stable"] {
        assert_eq!(skip_flow(&config, id, "github"), Ok(()));
    }
}

fn needing(inputs: &[&str], needs: &[&str]) -> Job {
    let mut job = job(inputs);
    job.needs = needs.iter().map(|need| need.to_string()).collect();
    job
}

/// A job that needs a job with no `inputs` always runs: that job runs on every commit, and
/// what it makes can change each time.
#[test]
fn a_job_whose_need_always_runs_always_runs() {
    let config = config(vec![
        ("floating", job(&[])),
        ("combine", needing(&["src/**"], &["floating"])),
        ("report", needing(&["docs/**"], &["combine"])),
        ("lint", needing(&["src/**"], &[])),
    ]);
    for id in ["combine", "report"] {
        assert_eq!(
            skip_flow(&config, id, "github"),
            Err(AlwaysRuns::NeedAlwaysRuns),
            "{id}"
        );
    }
    assert_eq!(skip_flow(&config, "lint", "github"), Ok(()));
}

/// `always_run` takes away only the job's own skip flow: it still has a hash, so the jobs that
/// need it keep theirs. A need of its own that always runs still reaches them through it.
#[test]
fn always_run_stops_only_its_own_skip() {
    let mut build = job(&["src/**"]);
    build.always_run = true;
    let mut late = needing(&["src/**"], &["floating"]);
    late.always_run = true;
    let config = config(vec![
        ("build", build),
        ("test", needing(&["tests/**"], &["build"])),
        ("floating", job(&[])),
        ("late", late),
        ("report", needing(&["docs/**"], &["late"])),
    ]);
    assert_eq!(
        skip_flow(&config, "build", "github"),
        Err(AlwaysRuns::Configured)
    );
    assert_eq!(skip_flow(&config, "test", "github"), Ok(()));
    for id in ["late", "report"] {
        assert_eq!(
            skip_flow(&config, id, "github"),
            Err(AlwaysRuns::NeedAlwaysRuns),
            "{id}"
        );
    }
}

/// Every job takes cigen from the `cigen_install` job in job mode, so needing it doesn't
/// stop a job skipping.
#[test]
fn needing_the_install_job_doesnt_stop_a_skip() {
    let mut config = config(vec![
        ("build_cigen", job(&[])),
        ("test", needing(&["src/**"], &["build_cigen"])),
    ]);
    config.cigen_install = CigenInstall::Job("build_cigen".into());
    assert_eq!(skip_flow(&config, "test", "github"), Ok(()));
}

/// An instance named like the install job isn't it: the install job is found by its
/// config id, so a no-inputs job whose instance is called `build_cigen` still stops a skip.
#[test]
fn an_instance_named_like_the_install_job_isnt_it() {
    let mut fetch = job(&[]);
    fetch.config_id = Some("fetch".into());
    let mut install = job(&[]);
    install.config_id = Some("build_cigen".into());
    let mut config = config(vec![
        ("build_cigen", fetch),
        ("default_build_cigen", install),
        ("test", needing(&["src/**"], &["build_cigen"])),
    ]);
    config.cigen_install = CigenInstall::Job("build_cigen".into());
    assert_eq!(
        skip_flow(&config, "test", "github"),
        Err(AlwaysRuns::NeedAlwaysRuns)
    );
}

fn approval(needs: &[&str]) -> Job {
    let mut job = needing(&[], needs);
    job.circleci = Some(serde_yaml::from_str("type: approval").unwrap());
    job
}

/// An approval job has no steps and hands nothing on: the walk goes through it to its needs.
#[test]
fn an_approval_job_passes_its_needs_through() {
    let built = config(vec![
        ("build", job(&["src/**"])),
        ("hold", approval(&["build"])),
        ("deploy", needing(&["deploy/**"], &["hold"])),
    ]);
    assert_eq!(skip_flow(&built, "deploy", "circleci"), Ok(()));
    assert_eq!(
        skip_flow(&built, "hold", "circleci"),
        Err(AlwaysRuns::NoInputs)
    );

    // A job without inputs before the approval still makes `deploy` run.
    let config = config(vec![
        ("fetch", job(&[])),
        ("hold", approval(&["fetch"])),
        ("deploy", needing(&["deploy/**"], &["hold"])),
    ]);
    assert_eq!(
        skip_flow(&config, "deploy", "circleci"),
        Err(AlwaysRuns::NeedAlwaysRuns)
    );
}

/// Stage `post` needs stage `pre`, whose `setup` job has no inputs.
fn staged() -> CigenConfig {
    let mut setup = job(&[]);
    setup.stage = Some("pre".into());
    setup.workflow = Some("ci".into());
    let mut after = job(&["src/**"]);
    after.stage = Some("post".into());
    after.workflow = Some("ci".into());
    let mut config = config(vec![("setup", setup), ("after", after)]);
    let workflow: crate::schema::WorkflowConfig =
        serde_yaml::from_str("stages:\n  - name: pre\n  - name: post\n    needs: [pre]\n")
            .expect("a workflow");
    config.workflows.insert("ci".into(), workflow);
    config
}

#[test]
fn a_stage_need_counts_like_a_written_one() {
    assert_eq!(
        skip_flow(&staged(), "after", "github"),
        Err(AlwaysRuns::NeedAlwaysRuns)
    );
}

#[test]
fn an_expanded_config_reads_its_needs_as_they_are() {
    let mut config = staged();
    crate::orchestrator::expand_instances(&mut config).expect("expands");
    let after = config
        .jobs
        .iter()
        .find(|(_, job)| job.config_id.as_deref() == Some("after"))
        .map(|(id, _)| id.clone())
        .expect("an instance of after");
    assert_eq!(
        skip_flow(&config, &after, "github"),
        Err(AlwaysRuns::NeedAlwaysRuns)
    );
}

#[test]
fn a_checkout_that_moves_the_tree_runs_the_job_and_every_job_that_needs_it() {
    use crate::checkout_options::TreeChange;
    for (options, change) in [
        ("ref: stable", TreeChange::OtherRef),
        ("sparse-checkout: src", TreeChange::Sparse),
        ("path: app", TreeChange::Elsewhere),
        ("lfs: ${{ env.LFS }}", TreeChange::Expression),
    ] {
        let mut build = job(&["src/**"]);
        build.checkout = Some(serde_yaml::from_str(options).unwrap());
        let mut test = job(&["tests/**"]);
        test.needs = vec!["build".into()];
        let config = config(vec![("build", build), ("test", test)]);
        for provider in ["github", "circleci"] {
            assert_eq!(
                skip_flow(&config, "build", provider),
                Err(AlwaysRuns::CheckoutElsewhere(change)),
                "{options}"
            );
            assert_eq!(
                skip_flow(&config, "test", provider),
                Err(AlwaysRuns::NeedAlwaysRuns),
                "{options}"
            );
        }
    }
    // Options that leave this commit's files alone keep the skip.
    let mut build = job(&["src/**"]);
    build.checkout =
        Some(serde_yaml::from_str("fetch-depth: 0\ntoken: ${{ secrets.TOKEN }}").unwrap());
    let config = config(vec![("build", build)]);
    assert_eq!(skip_flow(&config, "build", "github"), Ok(()));
}
