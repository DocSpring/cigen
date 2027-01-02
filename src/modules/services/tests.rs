use super::*;
use crate::schema::Step;

fn services(params: &str, image: &str) -> Result<Box<dyn Module>> {
    let params: Mapping = serde_yaml::from_str(params).unwrap();
    let root = std::env::temp_dir();
    load(
        &params,
        &Context {
            root: &root,
            image,
            job: "test",
            hashed: false,
            env: Vec::new(),
            default_branch: "main",
        },
    )
}

fn error(params: &str) -> String {
    format!("{:#}", services(params, "").err().expect(params))
}

fn script(step: &Step) -> &str {
    match step {
        Step::Run(run) => run.run.command(),
        other => panic!("expected a run step, got {other:?}"),
    }
}

/// A run step's `env`.
fn step_env(step: &Step) -> &std::collections::BTreeMap<String, String> {
    match step {
        Step::Run(run) => &run.env,
        other => panic!("expected a run step, got {other:?}"),
    }
}

#[test]
fn github_gets_health_checked_containers_and_their_connection_variables() {
    let module = services("{postgres: \"17\", redis: \"7.4\", durable: true}", "").unwrap();
    let github = module.expand("github").unwrap();
    let postgres = &github.services["postgres"];
    assert_eq!(postgres.image, "postgres:17");
    assert_eq!(
        postgres.environment,
        BTreeMap::from([("POSTGRES_PASSWORD".to_string(), "postgres".to_string())])
    );
    // A container port alone: Docker picks a free host port, so jobs on one runner never clash.
    assert_eq!(postgres.ports, ["5432"]);
    assert_eq!(
        postgres.options.as_deref(),
        Some(
            "--health-cmd \"pg_isready -h 127.0.0.1 -p 5432\" --health-interval 2s --health-timeout 5s --health-retries 30"
        )
    );
    assert_eq!(github.services["redis"].image, "redis:7.4");
    assert_eq!(github.before.len(), 1);
    assert_eq!(
        script(&github.before[0]),
        "{\n  \
         printf '%s\\n' \"PGHOST=${CIGEN_HOST_0}\"\n  \
         printf '%s\\n' \"PGPORT=${CIGEN_PORT_0}\"\n  \
         printf '%s\\n' \"PGUSER=postgres\"\n  \
         printf '%s\\n' \"PGPASSWORD=postgres\"\n  \
         printf '%s\\n' \"PGDATABASE=postgres\"\n  \
         printf '%s\\n' \"DATABASE_URL=postgres://postgres:postgres@${CIGEN_HOST_0}:${CIGEN_PORT_0}/postgres\"\n  \
         printf '%s\\n' \"REDIS_HOST=${CIGEN_HOST_1}\"\n  \
         printf '%s\\n' \"REDIS_PORT=${CIGEN_PORT_1}\"\n  \
         printf '%s\\n' \"REDIS_URL=redis://${CIGEN_HOST_1}:${CIGEN_PORT_1}\"\n\
         } >> \"$GITHUB_ENV\"\n"
    );
    // Each host and port is a GitHub expression, read through the step's `env` (#584).
    let env: Vec<(&str, &str)> = step_env(&github.before[0])
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    assert_eq!(
        env,
        [
            (
                "CIGEN_HOST_0",
                "${{ job.container.id && 'postgres' || '127.0.0.1' }}"
            ),
            (
                "CIGEN_HOST_1",
                "${{ job.container.id && 'redis' || '127.0.0.1' }}"
            ),
            (
                "CIGEN_PORT_0",
                "${{ job.container.id && '5432' || job.services.postgres.ports['5432'] }}"
            ),
            (
                "CIGEN_PORT_1",
                "${{ job.container.id && '6379' || job.services.redis.ports['6379'] }}"
            ),
        ]
    );
}

#[test]
fn circleci_runs_them_beside_the_job_and_waits_for_their_ports() {
    let module = services("{mysql: \"8.4\", redis: \"7.4\"}", "cimg/base:current").unwrap();
    let circleci = module.expand("circleci").unwrap();
    let mysql = &circleci.services["mysql"];
    assert_eq!(mysql.image, "mysql:8.4");
    assert!(mysql.ports.is_empty() && mysql.options.is_none());
    let wait = script(&circleci.before[0]);
    assert!(wait.contains("for port in 6379 3306; do\n"), "{wait}");
    assert!(
        wait.contains("until bash -c \"exec 3<>/dev/tcp/127.0.0.1/$port\" 2>/dev/null; do"),
        "{wait}"
    );
    assert!(
        wait.contains(
            "printf '%s\\n' 'export DATABASE_URL=mysql://root:mysql@127.0.0.1:3306/test' >> \"$BASH_ENV\"\n"
        ),
        "{wait}"
    );
    assert!(
        wait.contains(
            "printf '%s\\n' 'export REDIS_URL=redis://127.0.0.1:6379' >> \"$BASH_ENV\"\n"
        ),
        "{wait}"
    );

    // The `mysql` client takes no user from the environment, so it gets an options file.
    assert!(
        wait.contains(
            "printf '%s\\n' \"[client]\" \"user=root\" \"password=mysql\" \"host=127.0.0.1\" \"port=3306\" \"[mysql]\" \"database=test\" > \"$HOME/.my.cnf\"\n"
        ),
        "{wait}"
    );
    assert!(!wait.contains("MYSQL_PWD"), "{wait}");

    // No image, or a runner label (the default), leaves nothing for services to run beside.
    for image in ["", "ubuntu-latest", "ubuntu-24.04", "depot-ubuntu-24.04"] {
        let module = services("{redis: \"7.4\"}", image).unwrap();
        let message = format!("{:#}", module.expand("circleci").unwrap_err());
        assert!(
            message.contains("the job needs an `image`"),
            "{image}: {message}"
        );
    }
}

#[test]
fn a_pinned_digest_name_and_env_are_used_as_given() {
    let digest = format!("postgres:17@sha256:{}", "a".repeat(64));
    let module = services(
        &format!("postgres: {{ image: \"{digest}\", name: db, env: {{ POSTGRES_USER: app, POSTGRES_DB: app_test, POSTGRES_INITDB_ARGS: --data-checksums }} }}"),
        "",
    )
    .unwrap();
    let github = module.expand("github").unwrap();
    let db = &github.services["db"];
    assert_eq!(db.image, digest);
    assert_eq!(db.environment["POSTGRES_INITDB_ARGS"], "--data-checksums");
    let connect = script(&github.before[0]);
    assert!(
        step_env(&github.before[0])["CIGEN_PORT_0"].contains("job.services.db.ports['5432']"),
        "{connect}"
    );
    assert!(
        connect.contains(
            "DATABASE_URL=postgres://app:postgres@${CIGEN_HOST_0}:${CIGEN_PORT_0}/app_test"
        ),
        "{connect}"
    );
}

#[test]
fn two_databases_set_no_database_url() {
    let module = services("{postgres: \"17\", mysql: \"8.4\"}", "").unwrap();
    let connect = script(&module.expand("github").unwrap().before[0]).to_string();
    assert!(!connect.contains("DATABASE_URL"), "{connect}");
    assert!(
        connect.contains("PGHOST=") && connect.contains("MYSQL_HOST="),
        "{connect}"
    );
}

#[test]
fn what_runs_is_in_the_resolved_parameters() {
    let resolved = |params: &str| services(params, "").unwrap().resolved();
    let base = resolved("{postgres: \"17\"}");
    for changed in [
        "{postgres: \"16\"}",
        "{postgres: { image: \"postgres:17-alpine\" }}",
        "{postgres: { version: \"17\", name: db }}",
        "{postgres: { version: \"17\", env: { POSTGRES_DB: other } }}",
        "{postgres: \"17\", redis: \"7.4\"}",
        "{postgres: { version: \"17\", port: default }}",
        "{postgres: { version: \"17\", variables: false }}",
    ] {
        assert_ne!(resolved(changed), base, "{changed}");
    }
}

#[test]
fn mistakes_fail_with_a_fix() {
    for (params, expected) in [
        ("{}", "list at least one service"),
        ("{postgres: {}}", "needs a `version`"),
        ("{postgres: 16.10}", "must be quoted"),
        ("{postgres: \"17 beta\"}", "isn't an image tag"),
        (
            "{postgres: { version: \"17\", image: \"postgres:17\" }}",
            "set `version` or `image`, not both",
        ),
        (
            "{postgres: { version: \"17\", port: 5433 }}",
            "must be `default`",
        ),
        (
            "{postgres: { version: \"17\", variables: none }}",
            "must be `false`",
        ),
        (
            "{postgres: { version: \"17\", socket: true }}",
            "unknown setting `socket`",
        ),
        (
            "{postgres: { version: \"17\", variables: false }, database_url: TEST_DATABASE_URL}",
            "no database (`postgres` or `mysql`) that sets its variables",
        ),
        (
            "{postgres: { version: \"17\", name: 1db }}",
            "must start with a letter",
        ),
        (
            "{postgres: \"17\", mysql: { version: \"8.4\", name: postgres }}",
            "both named `postgres`",
        ),
        // GitHub compares service ids without case.
        (
            "{postgres: { version: \"17\", name: My-db }, redis: { version: \"7\", name: my-db }}",
            "which GitHub reads as one service id",
        ),
        (
            "{postgres: { version: \"17\", env: { POSTGRES_USER: \"p@ss\" } }}",
            "must be letters, digits",
        ),
        (
            "{postgres: { version: \"17\", env: { POSTGRES_PASSWORD: \"a\\nb\" } }}",
            "no control characters",
        ),
        // The YAML writer breaks the line at U+2028, and parsers read it back differently.
        (
            "{postgres: { version: \"17\", env: { POSTGRES_PASSWORD: \"a\\u2028b\" } }}",
            "no spaces but ASCII's",
        ),
        (
            "{postgres: { version: \"17\", env: { POSTGRES_PASSWORD: \"a\\u00a0b\" } }}",
            "no spaces but ASCII's",
        ),
        (
            "{postgres: { version: \"17\", env: { POSTGRES_PASSWORD: \"a<<b\" } }}",
            "its own syntax",
        ),
        (
            "{mysql: { version: \"8.4\", env: { MYSQL_USER: app } }}",
            "without `MYSQL_PASSWORD`",
        ),
        (
            "{redis: { version: \"7\", env: { 1X: y } }}",
            "variable names",
        ),
    ] {
        let message = error(params);
        assert!(message.contains(expected), "{params}: {message}");
    }
    // A whole number is a tag as it is.
    assert!(services("{redis: 7}", "").is_ok());
}

/// `port: default` publishes the port as itself on GitHub; `variables: false` sets none, and
/// leaves the other database the one `DATABASE_URL` names.
#[test]
fn a_default_port_and_no_variables() {
    let module = services(
        "{postgres: \"17\", mysql: { version: \"8.4\", variables: false }, redis: { version: \"7\", port: default, variables: false }}",
        "cimg/base:current",
    )
    .unwrap();
    let github = module.expand("github").unwrap();
    assert_eq!(github.services["redis"].ports, ["6379:6379"]);
    assert_eq!(github.services["postgres"].ports, ["5432"]);
    let connect = script(&github.before[0]).to_string();
    assert!(connect.contains("DATABASE_URL=postgres://"), "{connect}");
    assert!(
        !connect.contains("REDIS_") && !connect.contains("MYSQL_"),
        "{connect}"
    );
    assert!(!connect.contains(".my.cnf"), "{connect}");

    // CircleCI still waits for every port, and sets only Postgres's variables.
    let circleci = module.expand("circleci").unwrap();
    let wait = script(&circleci.before[0]).to_string();
    assert!(wait.contains("for port in 5432 6379 3306; do"), "{wait}");
    assert!(
        !wait.contains("REDIS_") && !wait.contains("MYSQL_"),
        "{wait}"
    );
    assert!(wait.contains("PGHOST=127.0.0.1"), "{wait}");
}

mod database_url;
mod durability;
mod password;

/// MariaDB from 11.0 ships `mariadb-admin` and no `mysqladmin`, and MySQL ships only
/// `mysqladmin`, so the `mysql` service's check tries both: a MariaDB image set with `image`
/// gets healthy too (#435).
#[test]
fn the_mysql_check_works_on_mysql_and_mariadb_images() {
    let check = "--health-cmd \"mariadb-admin ping -h 127.0.0.1 -P 3306 --silent || mysqladmin ping -h 127.0.0.1 -P 3306 --silent\" --health-interval 2s --health-timeout 5s --health-retries 30";
    for spec in [
        "{mysql: \"8.4\", durable: true}",
        "{mysql: { image: \"mariadb:12.3\" }, durable: true}",
    ] {
        let module = services(spec, "").unwrap();
        let github = module.expand("github").unwrap();
        assert_eq!(
            github.services["mysql"].options.as_deref(),
            Some(check),
            "{spec}"
        );
    }
}
