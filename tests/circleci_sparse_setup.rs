//! A sparse setup checkout on CircleCI (`planner: { checkout: sparse }`): the setup job checks out
//! the config's folder, `.cigen/` and `.circleci/` with the root's files, as a blobless partial
//! clone, and reads every other file it hashes from git. It plans as a full checkout would: a
//! pass skips, and a change to a file the checkout left out runs the jobs that read it. Each
//! job's own checkout stays whole.
//!
//! mockci's remote is a `file://` path that allows filters and any object's ID in a fetch, as
//! GitHub does, so blobs come by ID after a depth-limited blobless clone. A fetch that fails
//! anyway fails open: the hash is used once and every job runs.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::partial_clone::{git, serve};

const BUILD: &str = "image: cimg/base:current\ninputs: \"src/**/*\"\nsteps:\n  - run:\n      name: Build\n      command: sh src/build.sh\n";

/// A project whose job reads `src/`, which a sparse setup checkout leaves out. `checkout` is the
/// top-level `circleci: { checkout }` settings.
fn fixture(checkout: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: circleci\nplanner:\n  checkout: sparse\n{checkout}"),
    )
    .write(".cigen/workflows/ci/jobs/build.yml", BUILD)
    .write("src/build.sh", "echo building\n")
    .write("README.md", "# fixture\n")
    .generate();
    serve(&repo);
    repo
}

/// The project's own fetch options, without the checkout command's depth.
const DEEP: &str = "circleci:\n  checkout:\n    fetch_options: --no-tags\n";

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    sim
}

fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

fn run_green(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let report = sim.run_circleci(&push(sha)).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

#[test]
fn the_setup_checkout_is_sparse_and_blobless_and_jobs_check_out_whole() {
    let repo = fixture(DEEP);
    let setup = std::fs::read_to_string(repo.path().join(".circleci/config.yml")).unwrap();
    assert!(
        setup.contains("git sparse-checkout set --cone '.cigen' '.circleci'")
            && setup.contains("fetch_options: --no-tags --filter=blob:none"),
        "{setup}"
    );
    let main = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    assert!(
        !main.contains("sparse-checkout") && !main.contains("blob:none"),
        "{main}"
    );
    let mut sim = simulator(&repo);
    let report = run_green(&mut sim, &repo.commit("initial"));
    let prepare = &report.job("setup").steps[0];
    assert!(
        prepare
            .log
            .contains("Sparse checkout of: .cigen, .circleci"),
        "{report}"
    );
    assert!(report.ran("build"), "{report}");
}

#[test]
fn a_pass_skips_and_a_change_the_checkout_left_out_runs_the_job() {
    let repo = fixture(DEEP);
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert!(run_green(&mut sim, &first).ran("build"));
    let report = run_green(&mut sim, &first);
    assert!(!report.ran("build"), "a pass skips: {report}");

    repo.write("README.md", "# fixture, edited\n");
    let readme = repo.commit("a file the job doesn't read");
    let report = run_green(&mut sim, &readme);
    assert!(!report.ran("build"), "{report}");

    repo.write("src/build.sh", "echo building more\n");
    let changed = repo.commit("a file only git has in the setup job");
    let report = run_green(&mut sim, &changed);
    assert!(report.ran("build"), "the changed input runs: {report}");
}

/// With the checkout command's own fetch options (`--depth 10`), whose depth covers this history.
#[test]
fn the_default_fetch_skips_a_pass_and_runs_a_change() {
    let repo = fixture("");
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert!(run_green(&mut sim, &first).ran("build"));
    assert!(!run_green(&mut sim, &first).ran("build"));
    repo.write("src/build.sh", "echo building more\n");
    let changed = repo.commit("a file only git has in the setup job");
    assert!(run_green(&mut sim, &changed).ran("build"));
}

/// With the default `--depth 10` and a history longer than that, a file the job reads, last
/// changed before the depth, is fetched by its blob's ID: a pass skips (a failed fetch would run
/// the job), and a change runs it.
#[test]
fn the_default_fetch_reads_a_file_older_than_the_depth() {
    let repo = fixture("");
    let mut sim = simulator(&repo);
    repo.commit("initial");
    for n in 0..12 {
        repo.write("README.md", &format!("# fixture {n}\n"));
        repo.commit("an edit the job doesn't read");
    }
    let deep = repo.rev("HEAD");
    assert_eq!(
        repo.git_output(&["rev-list", "--count", "HEAD"]).trim(),
        "13"
    );
    assert!(run_green(&mut sim, &deep).ran("build"));
    let report = run_green(&mut sim, &deep);
    assert!(!report.ran("build"), "a pass skips: {report}");
    repo.write("src/build.sh", "echo building more\n");
    let changed = repo.commit("a file only git has in the setup job");
    assert!(run_green(&mut sim, &changed).ran("build"));
}

/// A job a `.star` file builds from a file outside `.cigen/`, which the sparse setup checkout
/// leaves out: the evaluator reads it from git, so the setup job builds the job a full checkout
/// builds. Its input (`e2e/run.sh`) never changes, so its definition alone decides: a pass skips, an edit that leaves the job the same skips, and one that changes it runs.
#[test]
fn a_star_job_reads_what_the_checkout_left_out_from_git() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\nplanner:\n  checkout: sparse\n",
    )
    .write(
        ".cigen/jobs.star",
        r#"
browsers = yaml.decode(repo.read("e2e/browsers.yml"))["browsers"]
cigen.job("ci", "e2e", image = "cimg/base:current", inputs = "e2e/run.sh",
          steps = [{"run": {"name": "E2E", "command": "echo " + " ".join(browsers)}}])
"#,
    )
    .write("e2e/browsers.yml", "browsers: [chrome, firefox]\n")
    .write("e2e/run.sh", "echo e2e\n")
    .write("README.md", "# fixture\n");
    // `repo.*` sees tracked files only.
    git(repo.path(), &["add", "--all"]);
    repo.generate();
    serve(&repo);
    let main = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    assert!(main.contains("echo chrome firefox"), "{main}");

    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert!(run_green(&mut sim, &first).ran("e2e"));
    let report = run_green(&mut sim, &first);
    assert!(!report.ran("e2e"), "a pass skips: {report}");

    repo.write(
        "e2e/browsers.yml",
        "# reviewed\nbrowsers: [chrome, firefox]\n",
    );
    let comment = repo.commit("a comment: the job resolves the same");
    let report = run_green(&mut sim, &comment);
    assert!(!report.ran("e2e"), "{report}");

    // Nothing is regenerated: the committed `main.yml` still has the old job. The setup job
    // evaluates the `.star` files from the commit under test, so it hashes the new definition.
    repo.write("e2e/browsers.yml", "browsers: [chrome, firefox, webkit]\n");
    let changed = repo.commit("a browser more");
    assert_eq!(
        std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap(),
        main,
        "the generated file is the one committed before the change"
    );
    let report = run_green(&mut sim, &changed);
    assert!(report.ran("e2e"), "the changed job runs: {report}");
}
