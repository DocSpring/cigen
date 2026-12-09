//! #494: durability is off unless `durable: true`. Both providers start each server with the
//! flags as the service's command (#541): a list on CircleCI, one string on GitHub.
use super::*;
use crate::modules::ServiceCommand;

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

fn command(params: &str, kind: &str) -> ServiceCommand {
    let module = services(params, "cimg/base:current").unwrap();
    module.expand("circleci").unwrap().services[kind]
        .command
        .clone()
}

fn github_command(params: &str, kind: &str) -> ServiceCommand {
    services(params, "")
        .unwrap()
        .expand("github")
        .unwrap()
        .services[kind]
        .command
        .clone()
}

fn args(list: &[&str]) -> ServiceCommand {
    ServiceCommand::Args(list.iter().map(|arg| arg.to_string()).collect())
}

const ALL: &str = "{postgres: \"17\", mysql: \"8.4\", redis: \"7.4\"}";

#[test]
fn github_starts_each_server_with_the_flags() {
    let line = |text: &str| ServiceCommand::Line(text.to_string());
    assert_eq!(
        github_command(ALL, "postgres"),
        line("-c fsync=off -c synchronous_commit=off -c full_page_writes=off")
    );
    assert_eq!(
        github_command(ALL, "mysql"),
        line("--innodb-flush-log-at-trx-commit=0 --sync-binlog=0 --innodb-doublewrite=OFF")
    );
    // The runner reads `""` as an empty argument; `''` would reach Redis as two quotes.
    assert_eq!(
        github_command(ALL, "redis"),
        line("redis-server --save \"\" --appendonly no")
    );
}

/// The health check only checks readiness: no statements, no marker file.
#[test]
fn githubs_health_check_only_checks_readiness() {
    assert_eq!(health(ALL, "postgres"), "pg_isready -h 127.0.0.1 -p 5432");
    assert_eq!(
        health(ALL, "mysql"),
        "mariadb-admin ping -h 127.0.0.1 -P 3306 --silent || mysqladmin ping -h 127.0.0.1 -P 3306 --silent"
    );
    assert_eq!(health(ALL, "redis"), "redis-cli -h 127.0.0.1 -p 6379 ping");
}

/// The command and its rendering as the config's `services` holds it: a string on GitHub, a list
/// on CircleCI.
#[test]
fn the_definition_renders_each_providers_form() {
    let github = services(ALL, "").unwrap().expand("github").unwrap();
    let yaml = serde_yaml::to_string(&github.services["redis"]).unwrap();
    assert!(
        yaml.contains("command: redis-server --save \"\" --appendonly no"),
        "{yaml}"
    );
    let circleci = services(ALL, "cimg/base:current")
        .unwrap()
        .expand("circleci")
        .unwrap();
    let yaml = serde_yaml::to_string(&circleci.services["redis"]).unwrap();
    assert!(
        yaml.contains("command:\n- redis-server\n- --save\n- ''\n"),
        "{yaml}"
    );
}

#[test]
fn circleci_starts_each_server_with_the_flags() {
    assert_eq!(
        command(ALL, "postgres"),
        args(&[
            "-c",
            "fsync=off",
            "-c",
            "synchronous_commit=off",
            "-c",
            "full_page_writes=off"
        ])
    );
    assert_eq!(
        command(ALL, "mysql"),
        args(&[
            "--innodb-flush-log-at-trx-commit=0",
            "--sync-binlog=0",
            "--innodb-doublewrite=OFF"
        ])
    );
    // `cimg/redis` has no entrypoint: a command that starts with a flag would run as a program.
    assert_eq!(
        command(ALL, "redis"),
        args(&["redis-server", "--save", "", "--appendonly", "no"])
    );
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
        assert!(command(all, kind).is_none(), "{kind}");
        assert!(github_command(all, kind).is_none(), "{kind}");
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

/// A start flag needs no login, so a root password nobody knows is fine on GitHub too (it was
/// an error while the health check logged in as root to change the settings).
#[test]
fn any_root_password_works() {
    for env in [
        "MYSQL_RANDOM_ROOT_PASSWORD: \"yes\"",
        "MARIADB_RANDOM_ROOT_PASSWORD: \"1\"",
        "MARIADB_ROOT_PASSWORD_HASH: \"*AB\"",
    ] {
        let params = format!("{{mysql: {{ version: \"8.4\", env: {{ {env} }} }}}}");
        let github = services(&params, "").unwrap().expand("github");
        assert!(github.is_ok(), "{env}: {:?}", github.err());
    }
}

#[test]
fn durable_must_be_a_boolean() {
    for params in ["{redis: \"7\", durable: yes}", "{redis: \"7\", durable: 1}"] {
        assert!(error(params).contains("must be `true`"), "{params}");
    }
}
