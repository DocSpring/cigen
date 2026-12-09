//! #494: durability is off unless `durable: true`. GitHub's health check turns it off at run
//! time, once the server is ready; CircleCI starts the server with the flags.
use super::*;

const DONE: &str = "/tmp/cigen-durability-off";

fn health(params: &str, kind: &str) -> String {
    let github = services(params, "").unwrap().expand("github").unwrap();
    let options = github.services[kind].options.clone().unwrap();
    let health = options
        .strip_prefix("--health-cmd \"")
        .and_then(|rest| rest.split_once("\" --health-interval 2s"))
        .map(|(health, _)| health.to_string())
        .unwrap_or_else(|| panic!("{options}"));
    // The options hold the check in double quotes, so it may hold none itself.
    assert!(!health.contains('"'), "{health}");
    health
}

fn command(params: &str, kind: &str) -> Vec<String> {
    let module = services(params, "cimg/base:current").unwrap();
    module.expand("circleci").unwrap().services[kind]
        .command
        .clone()
}

#[test]
fn github_turns_postgres_durability_off_once_it_is_ready() {
    assert_eq!(
        health("{postgres: \"17\"}", "postgres"),
        format!(
            "pg_isready -h 127.0.0.1 -p 5432 && {{ [ -f {DONE} ] || {{ PGPASSWORD=$POSTGRES_PASSWORD psql -q -v ON_ERROR_STOP=1 -U postgres -d postgres -c 'ALTER SYSTEM SET fsync = off' -c 'ALTER SYSTEM SET synchronous_commit = off' -c 'ALTER SYSTEM SET full_page_writes = off' -c 'SELECT pg_reload_conf()' >/dev/null && touch {DONE}; }}; }}"
        )
    );
    // As the superuser `POSTGRES_USER` names.
    let app = health(
        "{postgres: { version: \"17\", env: { POSTGRES_USER: app } }}",
        "postgres",
    );
    assert!(app.contains(" -U app -d postgres "), "{app}");
}

#[test]
fn github_turns_mysql_durability_off_as_root() {
    let set = "-e 'SET GLOBAL innodb_flush_log_at_trx_commit = 0, GLOBAL sync_binlog = 0'";
    // The password is read in the container, so the check never holds it.
    let login = "MYSQL_PWD=${MARIADB_ROOT_PASSWORD:-$MYSQL_ROOT_PASSWORD} $client -uroot";
    let expected = format!(
        "{{ mariadb-admin ping -h 127.0.0.1 -P 3306 --silent || mysqladmin ping -h 127.0.0.1 -P 3306 --silent; }} && {{ [ -f {DONE} ] || {{ client=$(command -v mariadb || command -v mysql) && {login} {set} && touch {DONE}; }}; }}"
    );
    assert_eq!(health("{mysql: \"8.4\"}", "mysql"), expected);
    // Any root password, MariaDB's own variable included: the check is the same.
    for env in [
        "MYSQL_USER: app, MYSQL_PASSWORD: secret, MYSQL_ROOT_PASSWORD: \"p w'$x\\\"`\"",
        "MARIADB_ROOT_PASSWORD: \"it's\"",
        "MYSQL_ROOT_PASSWORD: \"\", MYSQL_ALLOW_EMPTY_PASSWORD: \"yes\", MYSQL_USER: a, MYSQL_PASSWORD: b",
    ] {
        let params = format!("{{mysql: {{ image: \"mariadb:12.3\", env: {{ {env} }} }}}}");
        assert_eq!(health(&params, "mysql"), expected, "{env}");
    }
}

#[test]
fn github_turns_redis_snapshots_off() {
    assert_eq!(
        health("{redis: \"7.4\"}", "redis"),
        format!(
            "redis-cli -h 127.0.0.1 -p 6379 ping && {{ [ -f {DONE} ] || {{ redis-cli -h 127.0.0.1 -p 6379 config set save '' | grep -qx OK && redis-cli -h 127.0.0.1 -p 6379 config set appendonly no | grep -qx OK && touch {DONE}; }}; }}"
        )
    );
}

#[test]
fn circleci_starts_each_server_with_the_flags() {
    let all = "{postgres: \"17\", mysql: \"8.4\", redis: \"7.4\"}";
    assert_eq!(
        command(all, "postgres"),
        [
            "-c",
            "fsync=off",
            "-c",
            "synchronous_commit=off",
            "-c",
            "full_page_writes=off"
        ]
    );
    assert_eq!(
        command(all, "mysql"),
        [
            "--innodb-flush-log-at-trx-commit=0",
            "--sync-binlog=0",
            "--innodb-doublewrite=OFF"
        ]
    );
    // `cimg/redis` has no entrypoint: a command that starts with a flag would run as a program.
    assert_eq!(
        command(all, "redis"),
        ["redis-server", "--save", "", "--appendonly", "no"]
    );
    // On GitHub the settings change in the health check, not the command (#541).
    let github = services(all, "").unwrap().expand("github").unwrap();
    assert!(github.services.values().all(|s| s.command.is_empty()));
}

#[test]
fn durable_true_keeps_the_defaults() {
    let all = "{postgres: \"17\", mysql: \"8.4\", redis: \"7.4\", durable: true}";
    for (kind, ready) in [
        ("postgres", "pg_isready -h 127.0.0.1 -p 5432"),
        (
            "mysql",
            "mariadb-admin ping -h 127.0.0.1 -P 3306 --silent || mysqladmin ping -h 127.0.0.1 -P 3306 --silent",
        ),
        ("redis", "redis-cli -h 127.0.0.1 -p 6379 ping"),
    ] {
        assert_eq!(health(all, kind), ready);
        assert!(command(all, kind).is_empty(), "{kind}");
    }
    // `durable: false` is the default, said out loud.
    assert_eq!(
        health("{redis: \"7.4\", durable: false}", "redis"),
        health("{redis: \"7.4\"}", "redis")
    );
}

/// What runs changes, so the job reruns.
#[test]
fn durable_is_in_the_resolved_parameters() {
    let resolved = |params: &str| services(params, "").unwrap().resolved();
    assert_ne!(
        resolved("{postgres: \"17\", durable: true}"),
        resolved("{postgres: \"17\"}")
    );
}

#[test]
fn a_root_login_the_check_cannot_use_is_an_error() {
    for (env, expected) in [
        (
            "MYSQL_RANDOM_ROOT_PASSWORD: \"yes\"",
            "sets `MYSQL_RANDOM_ROOT_PASSWORD`",
        ),
        (
            "MARIADB_RANDOM_ROOT_PASSWORD: \"1\"",
            "sets `MARIADB_RANDOM_ROOT_PASSWORD`",
        ),
        (
            "MARIADB_ROOT_PASSWORD_HASH: \"*AB\"",
            "sets `MARIADB_ROOT_PASSWORD_HASH`",
        ),
    ] {
        let params = format!("{{mysql: {{ version: \"8.4\", env: {{ {env} }} }}}}");
        let module = services(&params, "").unwrap();
        let message = format!("{:#}", module.expand("github").unwrap_err());
        assert!(message.contains(expected), "{env}: {message}");
        assert!(message.contains("durable: true"), "{env}: {message}");
        // CircleCI passes flags and logs in as nobody; `durable: true` checks nothing.
        let module = services(&params, "cimg/base:current").unwrap();
        assert!(module.expand("circleci").is_ok(), "{env}");
        let durable = format!("{{mysql: {{ version: \"8.4\", env: {{ {env} }} }}, durable: true}}");
        assert!(
            services(&durable, "").unwrap().expand("github").is_ok(),
            "{env}"
        );
    }
    for params in ["{redis: \"7\", durable: yes}", "{redis: \"7\", durable: 1}"] {
        assert!(error(params).contains("must be `true`"), "{params}");
    }
}
