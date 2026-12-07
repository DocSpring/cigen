//! The `services` module end to end in mockci: the job finds its services through the variables
//! the module sets, on the runner and in a container, and reruns when anything about a service
//! (or the variable its database URL goes in) changes. mockci starts no containers; it gives steps the `job` context GitHub would.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator, tests_ran};

/// A project whose `test` job uses the module with `services`, in `image` (empty: the runner).
fn services_fixture(services: &str, image: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n");
    write_job(&repo, services, image);
    repo.write("src/index.js", "export const one = 1;\n")
        .generate();
    repo
}

fn write_job(repo: &FixtureRepo, services: &str, image: &str) {
    let image = if image.is_empty() {
        String::new()
    } else {
        format!("image: {image}\n")
    };
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &format!(
            "{image}modules:\n  - services: {services}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: echo \"url=$DATABASE_URL redis=$REDIS_URL pg=$PGHOST:$PGPORT\"\n"
        ),
    );
}

#[test]
fn the_job_connects_on_the_runner_and_in_a_container() {
    // On the runner: 127.0.0.1 at the host port Docker picked (mockci starts at 32768).
    let repo = services_fixture("{ postgres: '17', redis: '7.4' }", "");
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(tests_ran(&run));
    let log = &run.job("test").step(TEST_STEP).log;
    assert!(
        log.contains(
            "url=postgres://postgres:postgres@127.0.0.1:32768/postgres redis=redis://127.0.0.1:32769 pg=127.0.0.1:32768"
        ),
        "{run}"
    );

    // In a container: the service's name, at its own port.
    let repo = services_fixture("{ postgres: '17', redis: '7.4' }", "node:22");
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(tests_ran(&run));
    let log = &run.job("test").step(TEST_STEP).log;
    assert!(
        log.contains(
            "url=postgres://postgres:postgres@postgres:5432/postgres redis=redis://redis:6379 pg=postgres:5432"
        ),
        "{run}"
    );
}

#[test]
fn database_url_false_leaves_it_unset_for_the_job() {
    let repo = services_fixture("{ postgres: '17', database_url: false }", "");
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(tests_ran(&run));
    let log = &run.job("test").step(TEST_STEP).log;
    assert!(log.contains("url= redis= pg=127.0.0.1:32768"), "{run}");
}

/// A suite that connects to `localhost:6379` whatever is set, and gives each parallel worker its
/// own Redis database unless `REDIS_URL` is set (#322): Redis at its own port, with no variables.
#[test]
fn a_service_on_its_default_port_with_no_variables() {
    let repo = services_fixture(
        "{ postgres: '17', redis: { version: '7.4', port: default, variables: false } }",
        "",
    );
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    assert!(workflow.contains("- 6379:6379\n"), "{workflow}");
    assert!(!workflow.contains("REDIS_URL="), "{workflow}");
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(tests_ran(&run));
    let log = &run.job("test").step(TEST_STEP).log;
    assert!(
        log.contains(
            "url=postgres://postgres:postgres@127.0.0.1:32768/postgres redis= pg=127.0.0.1:32768"
        ),
        "{run}"
    );

    // With no variables at all, there's no step to set them.
    let repo = services_fixture("{ redis: { version: '7.4', variables: false } }", "");
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    assert!(
        !workflow.contains("Connect to the job's services"),
        "{workflow}"
    );
    assert!(workflow.contains("image: redis:7.4"), "{workflow}");
}

#[test]
fn changing_a_service_reruns_the_job() {
    let base = "{ postgres: '17' }";
    for changed in [
        "{ postgres: '16' }",
        "{ postgres: { image: 'postgres:17@sha256:1111111111111111111111111111111111111111111111111111111111111111' } }",
        "{ postgres: { version: '17', name: db } }",
        "{ postgres: { version: '17', env: { POSTGRES_DB: app } } }",
        "{ postgres: { version: '17', env: { POSTGRES_INITDB_ARGS: --data-checksums } } }",
        "{ postgres: '17', redis: '7.4' }",
        "{ postgres: '17', database_url: false }",
        "{ postgres: '17', database_url: TEST_DATABASE_URL }",
        "{ postgres: { version: '17', port: default } }",
        "{ postgres: { version: '17', variables: false } }",
    ] {
        let repo = services_fixture(base, "");
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

        write_job(&repo, changed, "");
        repo.generate();
        let sha = repo.commit("change the service");
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(
            tests_ran(&run),
            "changing to {changed} should rerun the job\n{run}"
        );
    }
}

/// Two jobs: `db` uses the module, and `test` lists `test_services` (and the module, when
/// `test_module` is set).
fn two_jobs(repo: &FixtureRepo, version: &str, test_lines: &str) {
    repo.write(
        ".cigen/workflows/ci/jobs/db.yml",
        &format!(
            "modules:\n  - services: {{ postgres: '{version}' }}\ninputs: \"src/**\"\nsteps:\n  - run: echo db\n"
        ),
    )
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        &format!(
            "{test_lines}inputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: echo \"url=$DATABASE_URL\"\n"
        ),
    );
}

#[test]
fn a_job_that_names_a_modules_service_without_the_module_is_an_error() {
    // `test` would get the module's container from `db`'s module, but its hash would cover no
    // definition: changing `db`'s version would change what `test` runs against and skip it.
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write("src/index.js", "export const one = 1;\n");
    two_jobs(&repo, "17", "services: [postgres]\n");
    repo.commit("initial");

    let generate = support::cigen()
        .current_dir(repo.path())
        .args(["generate"])
        .output()
        .unwrap();
    assert!(!generate.status.success(), "{generate:?}");
    let stderr = String::from_utf8_lossy(&generate.stderr);
    assert!(
        stderr.contains("service `postgres` isn't defined under the top-level `services`")
            && stderr.contains("use the `services` module in this job too"),
        "{stderr}"
    );

    // `cigen hash` in CI refuses to hash the job rather than leave the service out.
    let hash = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(!hash.status.success(), "{hash:?}");
    let stderr = String::from_utf8_lossy(&hash.stderr);
    assert!(
        stderr.contains("service `postgres` isn't defined under the top-level `services`"),
        "{stderr}"
    );
}

#[test]
fn with_the_module_in_both_jobs_a_version_change_reruns_both() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write("src/index.js", "export const one = 1;\n");
    let test_module =
        |version: &str| format!("modules:\n  - services: {{ postgres: '{version}' }}\n");
    two_jobs(&repo, "17", &test_module("17"));
    repo.generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    two_jobs(&repo, "16", &test_module("16"));
    repo.generate();
    let run = sim
        .run(WORKFLOW, &push(&repo.commit("postgres 16")))
        .unwrap();
    assert!(tests_ran(&run), "{run}");
}

#[test]
fn the_mysql_client_logs_in_from_its_options_file() {
    // `mysql` takes no user from the environment: without `~/.my.cnf` it logs in as the OS user.
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "modules:\n  - services: { mysql: { version: '8.4', env: { MYSQL_DATABASE: app_test } } }\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: cat ~/.my.cnf && echo \"url=$DATABASE_URL\"\n",
        )
        .write("src/index.js", "export const one = 1;\n")
        .generate();
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(tests_ran(&run));
    let log = &run.job("test").step(TEST_STEP).log;
    assert!(
        log.contains(
            "[client]\nuser=root\npassword=mysql\nhost=127.0.0.1\nport=32768\n[mysql]\ndatabase=app_test\n"
        ),
        "{run}"
    );
    assert!(
        log.contains("url=mysql://root:mysql@127.0.0.1:32768/app_test"),
        "{run}"
    );
}

/// Two jobs whose modules ask for different versions of one service (#319).
fn two_versions(repo: &FixtureRepo, db: &str, test: &str) {
    for (job, version) in [("db", db), ("test", test)] {
        repo.write(
            &format!(".cigen/workflows/ci/jobs/{job}.yml"),
            &format!(
                "modules:\n  - services: {{ postgres: '{version}' }}\ninputs: \"src/**\"\nsteps:\n  \
                 - run:\n      name: Run tests\n      command: echo \"url=$DATABASE_URL\"\n"
            ),
        );
    }
    repo.generate();
}

/// Each job's hash holds its own service, whichever job's definition the config holds under the
/// plain name: changing one job's version reruns that job and not the other.
#[test]
fn each_job_reruns_for_its_own_version_of_a_shared_service_name() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write("src/index.js", "export const one = 1;\n");
    two_versions(&repo, "17", "16");
    let mut sim = simulator(&repo);
    let ran = |sim: &mut cigen_mockci::Simulator, sha: &str| {
        let run = sim.run(WORKFLOW, &push(sha)).unwrap();
        let ran = |job: &str| run.job(job).ran(TEST_STEP);
        (ran("db"), ran("test"))
    };
    let sha = repo.commit("initial");
    assert_eq!(ran(&mut sim, &sha), (true, true));
    assert_eq!(ran(&mut sim, &sha), (false, false));

    two_versions(&repo, "15", "16");
    assert_eq!(ran(&mut sim, &repo.commit("db's version")), (true, false));
    two_versions(&repo, "15", "14");
    assert_eq!(ran(&mut sim, &repo.commit("test's version")), (false, true));
    // The same version in both: one definition, and the pass each recorded for it still holds.
    two_versions(&repo, "15", "15");
    assert_eq!(ran(&mut sim, &repo.commit("the same")), (false, true));
    two_versions(&repo, "15", "14");
    assert_eq!(ran(&mut sim, &repo.commit("back")), (false, false));
}
