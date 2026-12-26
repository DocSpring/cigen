//! A default `working_directory` for CircleCI jobs: the project's `circleci:` block sets it, a
//! workflow's overrides it, and a job's own wins. Input placement reads the same resolved value
//! the generated job runs in, so a default moves where `~/x` places exactly as the same value on
//! the job does.

mod support;

use support::fixture_repo::FixtureRepo;

/// A project whose `test` job runs `~/repo/tools/check.sh`, with `project`, `workflow` and `job`
/// as the `circleci:` blocks' extra lines (each indented for its block).
fn repo(project: &str, workflow: &str, job: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: circleci\n{project}workflows:\n  ci:\n{workflow}    jobs:\n      test:\n        \
             image: cimg/base:current\n{job}        inputs: ['src/**']\n        steps:\n          \
             - run: sh ~/repo/tools/check.sh\n"
        ),
    )
    .write("src/lib.txt", "one\n")
    .write("tools/check.sh", "echo checking\n");
    repo.commit("initial");
    repo
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .args(["hash", "--job", "test"])
        .current_dir(repo.path())
        .env("CIGEN_IMAGE_DIGESTS", "")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(
        output.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    text.lines().last().unwrap_or_default().to_string()
}

/// The generated job's `working_directory`, from `.circleci/main.yml`.
fn generated(repo: &FixtureRepo) -> Option<String> {
    repo.generate();
    let text = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    let yaml: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    yaml["jobs"]["test"]["working_directory"]
        .as_str()
        .map(str::to_string)
}

const PROJECT: &str = "circleci:\n  working_directory: ~/repo\n";
const ON_JOB: &str = "        circleci:\n          working_directory: ~/repo\n";

/// The script a step names under the working directory is an input: editing it moves the hash.
fn places_the_script(repo: &FixtureRepo) -> bool {
    let before = hash(repo);
    repo.write("tools/check.sh", "echo checking again\n");
    repo.commit("edit the script");
    let after = hash(repo);
    repo.write("tools/check.sh", "echo checking\n");
    repo.commit("put the script back");
    after != before
}

/// The project's default and the same value on the job place `~/repo/tools/check.sh` alike: the
/// job runs in `~/repo`, and the script is an input of both. (Each config's text is hashed too,
/// so the two hashes themselves differ.)
#[test]
fn a_project_default_places_inputs_as_the_same_value_on_the_job_does() {
    let default = repo(PROJECT, "", "");
    let on_job = repo("", "", ON_JOB);
    assert_eq!(generated(&default).as_deref(), Some("~/repo"));
    assert_eq!(generated(&on_job).as_deref(), Some("~/repo"));
    assert!(places_the_script(&default));
    assert!(places_the_script(&on_job));
}

/// A workflow's default overrides the project's, and a job's own value overrides both.
#[test]
fn a_workflow_default_overrides_the_project_and_a_job_overrides_both() {
    let workflow = "    circleci:\n      working_directory: ~/repo\n";
    let overridden = repo(
        "circleci:\n  working_directory: ~/elsewhere\n",
        workflow,
        "",
    );
    assert_eq!(generated(&overridden).as_deref(), Some("~/repo"));
    assert!(places_the_script(&overridden));
    // In `~/own`, the step's `~/repo` can't be placed, so it's set aside.
    let job_wins = repo(
        &format!("{PROJECT}strict_inputs: false\n"),
        workflow,
        "        circleci:\n          working_directory: ~/own\n",
    );
    assert_eq!(generated(&job_wins).as_deref(), Some("~/own"));
}

/// Without a default, a job runs in CircleCI's `~/project`, as before, and writes no key.
#[test]
fn without_a_default_the_job_has_no_working_directory() {
    // Outside `~/project`, `~/repo` can't be placed: set the step aside to generate at all.
    assert_eq!(generated(&repo("strict_inputs: false\n", "", "")), None);
}

/// The project's and workflow's blocks lose the key: CircleCI takes it only on a job.
#[test]
fn the_default_isnt_written_anywhere_but_the_jobs() {
    let repo = repo(
        PROJECT,
        "    circleci:\n      working_directory: ~/repo\n",
        "",
    );
    repo.generate();
    for file in [".circleci/main.yml", ".circleci/config.yml"] {
        let text = std::fs::read_to_string(repo.path().join(file)).unwrap();
        let yaml: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
        assert!(yaml.get("working_directory").is_none(), "{file}:\n{text}");
        if let Some(workflows) = yaml["workflows"].as_mapping() {
            for (name, workflow) in workflows {
                assert!(
                    workflow.get("working_directory").is_none(),
                    "{file} workflow {name:?}:\n{text}"
                );
            }
        }
    }
}

/// A value that isn't a directory is refused where it's written.
#[test]
fn a_default_that_isnt_a_string_is_refused() {
    let repo = repo("circleci:\n  working_directory: [a]\n", "", "");
    let error = repo.try_generate().expect_err("a list isn't a directory");
    assert!(
        error.contains("`working_directory` must be a directory"),
        "{error}"
    );
}

/// The regression, end to end in mockci: with a project default of `~/repo`, the job runs in
/// `~/repo`, reads `~/repo/tools/check.sh`, and an edit to that file runs it again. On main the
/// default moved placement but not the job, which ran in `~/project`.
#[test]
fn a_project_default_runs_the_job_where_its_inputs_were_placed() {
    use cigen_mockci::{Event, Outcome, Simulator};
    let repo = repo(PROJECT, "", "");
    repo.generate();
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    let mut run = |message: &str| {
        let sha = repo.commit(message);
        sim.run_circleci(&Event::Push {
            branch: "main".into(),
            sha,
        })
        .expect("run the pipeline")
    };
    let first = run("generated");
    let test = first.job("test");
    assert_eq!(test.result, Outcome::Success, "{first}");
    assert!(
        test.steps.iter().any(|step| step.log.contains("checking")),
        "{first}"
    );
    repo.write("tools/check.sh", "echo checking the edit\n");
    let edited = run("edit the script the job reads");
    let test = edited.job("test");
    assert!(
        test.steps
            .iter()
            .any(|step| step.log.contains("checking the edit")),
        "the edit to ~/repo/tools/check.sh didn't run the job:\n{edited}"
    );
}
