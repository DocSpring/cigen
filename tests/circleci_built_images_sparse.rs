//! Command inputs under a sparse planner checkout (#684's first review): each names the files it
//! reads (`reads:`), which join the checkout and the job's file inputs. Without that, a tag
//! script reading a file the checkout left out gave a wrong tag that stayed the same from commit
//! to commit, and a change to that file skipped every job.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

/// A base image tagged by a script that reads its Dockerfile and a versions file, a child image,
/// and a job that runs in the child, under a sparse planner checkout.
const CONFIG: &str = "provider: circleci
planner: { checkout: sparse }
workflows:
  ci:
    jobs:
      build_base:
        image: cimg/base:current
        inputs:
          - command: sh scripts/image_tag.sh
            name: BASE_TAG
            reads: [docker/base/**, versions/**]
        image_output: { name: example/base, tag: 'base-{BASE_TAG}' }
        steps:
          - run: echo \"pushing $CIGEN_IMAGE\"
      build_ci:
        image: cimg/base:current
        needs: [build_base]
        inputs: ['docker/ci/**']
        image_output: { name: example/ci, tag: 'ci-{hash}' }
        steps:
          - run: echo \"pushing $CIGEN_IMAGE\"
      test:
        image: { built_by: build_ci }
        inputs: ['src/**']
        steps:
          - run: echo testing
";

fn fixture(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write(
            "scripts/image_tag.sh",
            "cat docker/base/Dockerfile versions/tool | cksum | cut -d ' ' -f 1\n",
        )
        .write("docker/base/Dockerfile", "FROM debian\n")
        .write("docker/ci/Dockerfile", "FROM example/base\n")
        .write("versions/tool", "1.0\n")
        .write("src/app.txt", "one\n");
    repo
}

fn run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let report = sim
        .run_circleci(&Event::Push {
            branch: "main".into(),
            sha: sha.into(),
        })
        .expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    report
}

#[test]
fn a_change_to_a_file_the_tag_script_reads_reruns_every_job() {
    let repo = fixture(CONFIG);
    repo.generate();
    let setup = std::fs::read_to_string(repo.path().join(".circleci/config.yml")).unwrap();
    let set = setup
        .lines()
        .find(|line| line.contains("sparse-checkout set"))
        .unwrap_or_else(|| panic!("no sparse set: {setup}"));
    for folder in ["'docker/base'", "'versions'", "'scripts'"] {
        assert!(set.contains(folder), "{folder}: {set}");
    }

    let first = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    let report = run(&mut sim, &first);
    let image = report.job("test").image.clone().expect("an image");
    assert_eq!(report.job("test").result, Outcome::Success, "{report}");

    repo.write("versions/tool", "2.0\n");
    let changed = repo.commit("versions");
    let report = run(&mut sim, &changed);
    for job in ["build_base", "build_ci", "test"] {
        assert_eq!(
            report.job(job).result,
            Outcome::Success,
            "{job} reruns: {report}"
        );
    }
    assert_ne!(report.job("test").image.as_ref(), Some(&image), "{report}");
}

#[test]
fn a_command_input_without_reads_is_refused_under_a_sparse_planner() {
    let repo = fixture(&CONFIG.replace("            reads: [docker/base/**, versions/**]\n", ""));
    let error = repo.try_generate().expect_err("generates");
    assert!(error.contains("has no `reads:`"), "{error}");

    let repo = fixture(&CONFIG.replace("[docker/base/**, versions/**]", "['**/*.lock']"));
    let error = repo.try_generate().expect_err("generates");
    assert!(
        error.contains("which a sparse planner checkout can't hold"),
        "{error}"
    );
}

/// A job's hash with `cigen hash`.
fn job_hash(repo: &FixtureRepo, job: &str) -> String {
    let output = support::cigen()
        .args(["hash", "--job", job])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[test]
fn a_file_a_command_reads_is_an_input_whatever_the_command_prints() {
    // The command prints the same text whatever the file holds.
    let repo = fixture(&CONFIG.replace("sh scripts/image_tag.sh", "echo fixed"));
    repo.generate();
    repo.commit("initial");
    let before = job_hash(&repo, "build_base");
    repo.write("versions/tool", "2.0\n");
    repo.commit("versions");
    assert_ne!(
        job_hash(&repo, "build_base"),
        before,
        "versions/tool is an input"
    );
}
