//! A need can name one instance of a matrix job (`build-amd64`), and a matrix job's need can
//! read its own entry (`build-${{ matrix.arch }}`), so each instance waits only for its pair:
//! `test-amd64` for `build-amd64`, not for every architecture's build.

mod support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, TEST_STEP, WORKFLOW, push, simulator};

/// `build` and `test` over the same architectures, `test` with `needs` as given.
fn config(provider: &str, needs: &str, test_arches: &str) -> String {
    format!(
        "provider: {provider}\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        \
         inputs: ['src/${{{{ matrix.arch }}}}/**']\n        matrix:\n          arch: [amd64, arm64]\n        \
         steps:\n          - run:\n              name: Run tests\n              command: echo build ${{{{ matrix.arch }}}}\n      \
         test:\n        image: cimg/base:current\n        inputs: ['tests/**']\n        matrix:\n          arch: {test_arches}\n        \
         needs: {needs}\n        steps:\n          - run:\n              name: Run tests\n              command: echo test ${{{{ matrix.arch }}}}\n"
    )
}

fn fixture(provider: &str, needs: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &config(provider, needs, "[amd64, arm64]"),
    )
    .write("src/amd64/a", "a\n")
    .write("src/arm64/b", "b\n")
    .write("tests/t", "t\n")
    .generate();
    repo
}

fn yaml(repo: &FixtureRepo, path: &str) -> serde_yaml::Value {
    serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(path)).unwrap()).unwrap()
}

/// The jobs a CircleCI workflow entry requires, cigen's own jobs left out.
fn circleci_requires(repo: &FixtureRepo, job: &str) -> Vec<String> {
    let main = yaml(repo, ".circleci/main.yml");
    let entries = main["workflows"]["ci"]["jobs"].as_sequence().unwrap();
    let entry = entries
        .iter()
        .find_map(|entry| entry.as_mapping()?.get(job))
        .unwrap_or_else(|| panic!("no `{job}` in the ci workflow: {entries:?}"));
    entry["requires"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|need| need.as_str().unwrap().to_string())
        .filter(|need| !need.starts_with("cigen"))
        .collect()
}

#[test]
fn each_circleci_instance_requires_only_its_pair() {
    let repo = fixture("circleci", "['build-${{ matrix.arch }}']");
    assert_eq!(circleci_requires(&repo, "test-amd64"), ["build-amd64"]);
    assert_eq!(circleci_requires(&repo, "test-arm64"), ["build-arm64"]);
}

#[test]
fn each_github_instance_needs_only_its_pair() {
    let repo = fixture("github", "['build-${{ matrix.arch }}']");
    let workflow = yaml(&repo, ".github/workflows/ci.yml");
    for arch in ["amd64", "arm64"] {
        let needs: Vec<&str> = workflow["jobs"][format!("test-{arch}").as_str()]["needs"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|need| need.as_str().unwrap())
            .filter(|need| !need.starts_with("cigen"))
            .collect();
        assert_eq!(needs, [format!("build-{arch}")], "{workflow:?}");
    }
}

#[test]
fn a_need_can_name_one_instance() {
    let repo = fixture("circleci", "[build-arm64]");
    assert_eq!(circleci_requires(&repo, "test-amd64"), ["build-arm64"]);
    assert_eq!(circleci_requires(&repo, "test-arm64"), ["build-arm64"]);
}

#[test]
fn an_instance_whose_pair_doesnt_exist_is_an_error() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &config(
            "circleci",
            "['build-${{ matrix.arch }}']",
            "[amd64, riscv64]",
        ),
    );
    let error = repo.try_generate().unwrap_err();
    assert!(
        error.contains("`test-riscv64` needs `build-riscv64`, which isn't a job or an instance"),
        "{error}"
    );
    assert!(error.contains("build-amd64, build-arm64"), "{error}");
}

#[test]
fn a_job_without_a_matrix_cant_read_one_in_its_needs() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        \
         steps:\n          - run: make\n      test:\n        image: cimg/base:current\n        \
         needs: ['build-${{ matrix.arch }}']\n        steps:\n          - run: make test\n",
    );
    let error = repo.try_generate().unwrap_err();
    assert!(error.contains("has no `matrix:`"), "{error}");
}

/// True when the job did its work; false when it skipped.
fn ran(run: &RunReport, job: &str) -> bool {
    let report = run.job(job);
    assert_eq!(report.result, Outcome::Success, "{run}");
    assert_ne!(report.ran(TEST_STEP), report.ran(SKIP_STEP), "{run}");
    report.ran(TEST_STEP)
}

#[test]
fn a_change_to_the_pair_reruns_the_instance_that_needs_it() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/build.yml",
            "matrix:\n  arch: [amd64, arm64]\ninputs: \"src/${{ matrix.arch }}/**\"\nsteps:\n  - run:\n      \
             name: Run tests\n      command: echo build ${{ matrix.arch }}\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "matrix:\n  arch: [amd64, arm64]\nneeds: ['build-${{ matrix.arch }}']\ninputs: \"tests/**\"\n\
             steps:\n  - run:\n      name: Run tests\n      command: echo test ${{ matrix.arch }}\n",
        )
        .write("src/amd64/a", "a\n")
        .write("src/arm64/b", "b\n")
        .write("tests/t", "t\n")
        .generate();
    let mut sim = simulator(&repo);
    let first = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(
        ran(&first, "test-amd64") && ran(&first, "test-arm64"),
        "{first}"
    );
    let same = sim.run(WORKFLOW, &push(&repo.commit("same"))).unwrap();
    assert!(
        !ran(&same, "test-amd64") && !ran(&same, "test-arm64"),
        "{same}"
    );

    repo.write("src/amd64/a", "changed\n");
    let changed = sim.run(WORKFLOW, &push(&repo.commit("amd64"))).unwrap();
    assert!(ran(&changed, "build-amd64"), "{changed}");
    assert!(
        ran(&changed, "test-amd64"),
        "the instance that needs the rerun build reruns too\n{changed}"
    );
    assert!(!ran(&changed, "build-arm64"), "{changed}");
    assert!(
        !ran(&changed, "test-arm64"),
        "an instance hashes only its pair, not every instance of the job it needs\n{changed}"
    );
}

/// A plain job that needs the whole matrix job still reruns when any one instance does, and a
/// matrix job with paired needs hashes the same as before for a job that needs all of it.
#[test]
fn a_job_that_needs_every_instance_reruns_on_any_of_them() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/build.yml",
            "matrix:\n  arch: [amd64, arm64]\ninputs: \"src/${{ matrix.arch }}/**\"\nsteps:\n  - run:\n      \
             name: Run tests\n      command: echo build ${{ matrix.arch }}\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "matrix:\n  arch: [amd64, arm64]\nneeds: ['build-${{ matrix.arch }}']\ninputs: \"tests/**\"\n\
             steps:\n  - run:\n      name: Run tests\n      command: echo test ${{ matrix.arch }}\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/report.yml",
            "needs: [test]\ninputs: \"tests/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: echo report\n",
        )
        .write("src/amd64/a", "a\n")
        .write("src/arm64/b", "b\n")
        .write("tests/t", "t\n")
        .generate();
    let mut sim = simulator(&repo);
    sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    repo.write("src/arm64/b", "changed\n");
    let changed = sim.run(WORKFLOW, &push(&repo.commit("arm64"))).unwrap();
    assert!(!ran(&changed, "test-amd64"), "{changed}");
    assert!(ran(&changed, "test-arm64"), "{changed}");
    assert!(
        ran(&changed, "report"),
        "a job that needs every instance reruns when one does\n{changed}"
    );
}

/// A job named like another job's instance makes `needs: [build-amd64]` mean either: refused.
#[test]
fn a_job_named_like_an_instance_is_an_error() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        \
         matrix:\n          arch: [amd64, arm64]\n        steps:\n          - run: make\n      build-amd64:\n        \
         image: cimg/base:current\n        matrix:\n          v: [x]\n        steps:\n          - run: make\n      \
         test:\n        image: cimg/base:current\n        needs: [build-amd64]\n        steps:\n          - run: make test\n",
    );
    let error = repo.try_generate().unwrap_err();
    assert!(
        error.contains(
            "job `build-amd64` has the same name as an instance of matrix job `build`, so a need on \
             `build-amd64` could mean either"
        ),
        "{error}"
    );
}

/// `after` naming the instance a paired need waits for would let it start without it.
#[test]
fn after_cant_name_an_instance_the_paired_needs_wait_for() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &config("circleci", "['build-${{ matrix.arch }}']", "[amd64, arm64]").replace(
            "        needs:",
            "        after: [build-amd64]\n        needs:",
        ),
    );
    let error = repo.try_generate().unwrap_err();
    assert!(
        error.contains(
            "instance `test-amd64` of job `test` has `build-amd64` in both its `needs` and its `after`"
        ),
        "{error}"
    );
}

/// A value job names clean (`3.2` → `build-3_2`) pairs the same way.
#[test]
fn a_value_with_a_dot_pairs_with_the_instance_named_for_it() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &config("circleci", "['build-${{ matrix.arch }}']", "['3.2', '3.3']")
            .replace("arch: [amd64, arm64]", "arch: ['3.2', '3.3']"),
    )
    .generate();
    assert_eq!(circleci_requires(&repo, "test-3_2"), ["build-3_2"]);
    assert_eq!(circleci_requires(&repo, "test-3_3"), ["build-3_3"]);
}

/// A job whose stage comes from its matrix row hashes the jobs its stage's `needs` bring in, and
/// only those: `report`, in `post` (which needs `us`), reruns for `build-us`, not `build-eu`.
#[test]
fn a_stage_from_the_matrix_row_hashes_its_stages_needs() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    stages:\n      - name: us\n      - name: eu\n      - name: post\n        \
         needs: [us]\n    jobs:\n      build:\n        matrix: [{ stage: us, r: us }, { stage: eu, r: eu }]\n        \
         inputs: ['src/${{ matrix.r }}/**']\n        steps:\n          - run:\n              name: Run tests\n              \
         command: echo ${{ matrix.r }}\n      report:\n        matrix: [{ stage: post }]\n        inputs: ['tests/**']\n        \
         steps:\n          - run:\n              name: Run tests\n              command: echo report\n",
    )
    .write("src/us/u", "u\n")
    .write("src/eu/e", "e\n")
    .write("tests/t", "t\n")
    .generate();
    let mut sim = simulator(&repo);
    let first = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(ran(&first, "report"), "{first}");

    repo.write("src/eu/e", "changed\n");
    let eu = sim.run(WORKFLOW, &push(&repo.commit("eu"))).unwrap();
    assert!(ran(&eu, "build-eu"), "{eu}");
    assert!(
        !ran(&eu, "report"),
        "report doesn't wait for build-eu\n{eu}"
    );

    repo.write("src/us/u", "changed\n");
    let us = sim.run(WORKFLOW, &push(&repo.commit("us"))).unwrap();
    assert!(ran(&us, "build-us"), "{us}");
    assert!(
        ran(&us, "report"),
        "report waits for build-us, so it reruns\n{us}"
    );
}

#[test]
fn a_circleci_style_matrix_reference_gets_a_hint() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &config("circleci", "['build-<< matrix.arch >>']", "[amd64, arm64]"),
    );
    let error = repo.try_generate().unwrap_err();
    assert!(
        error.contains("`${{ matrix.<key> }}`, not `<< matrix.<key> >>`"),
        "{error}"
    );
}
