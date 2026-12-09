//! Durability off, unless `durable: true` (#494). A CI container is thrown away after the job,
//! so a server that flushes every commit to disk pays for crash safety nothing ever uses. The
//! settings change only what a crash would lose, never what a query sees.
//!
//! - **CircleCI** sets a secondary image's `command`. The official images' entrypoints pass a
//!   command that starts with a flag to the server (`postgres`, `mysqld`, `redis-server`), so the
//!   command is the flags alone.
//! - **GitHub Actions** service containers take no command, only `docker create` options, and
//!   `--entrypoint` can't add arguments. Postgres reads no server settings from its environment
//!   (`POSTGRES_INITDB_ARGS` reaches `initdb`, whose `--set` only Postgres 16 and later have),
//!   and MySQL and Redis read none at all. All three change these settings at run time, so the
//!   health check, which runs inside the container and which GitHub waits for before the job's
//!   first step, changes them once the server is ready and leaves a file saying it has.
//!   InnoDB's doublewrite buffer can't be turned off at run time (MySQL refuses, MariaDB before
//!   11.0.6 too), so on GitHub it stays on; commits no longer wait for a flush either way.
use super::Configured;
use super::kinds::Kind;
use anyhow::{Result, bail};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// Postgres's settings: no flush on commit or at all, and no whole pages in the log after a
/// checkpoint, which only a torn write in a crash needs. All three take effect on a reload.
const POSTGRES: &[(&str, &str)] = &[
    ("fsync", "off"),
    ("synchronous_commit", "off"),
    ("full_page_writes", "off"),
];

/// InnoDB's log written and flushed once a second rather than at each commit, and the binary
/// log (on by default in MySQL 8) never flushed by the server. Both are dynamic.
const MYSQL: &[(&str, &str)] = &[
    ("innodb_flush_log_at_trx_commit", "0"),
    ("sync_binlog", "0"),
];

/// The file a GitHub health check leaves once it has turned durability off, so later checks
/// only check readiness.
const DONE: &str = "/tmp/cigen-durability-off";

/// The `durable` parameter: `false` when it's left out.
pub(super) fn durable(value: Option<&Value>) -> Result<bool> {
    match value {
        None => Ok(false),
        Some(Value::Bool(durable)) => Ok(*durable),
        Some(other) => bail!(
            "`durable: {}` must be `true` (keep each server's crash safety) or `false`",
            super::scalar_text(other)
        ),
    }
}

/// The command of `kind`'s CircleCI image: flags its entrypoint passes to the server. None with
/// `durable: true`.
pub(super) fn circleci_command(kind: &Kind, durable: bool) -> Vec<String> {
    if durable {
        return Vec::new();
    }
    match kind.name {
        "postgres" => POSTGRES
            .iter()
            .flat_map(|(name, value)| ["-c".to_string(), format!("{name}={value}")])
            .collect(),
        "mysql" => MYSQL
            .iter()
            .map(|(name, value)| format!("--{}={value}", name.replace('_', "-")))
            .chain(["--innodb-doublewrite=OFF".to_string()])
            .collect(),
        "redis" => ["--save", "", "--appendonly", "no"]
            .map(String::from)
            .to_vec(),
        other => unreachable!("no durability settings for `{other}`"),
    }
}

/// The command GitHub's health check runs in `service`'s container: its readiness check, then,
/// the first time the server is ready, the statements that turn durability off. A statement that
/// fails fails the check, so a server whose settings didn't change never passes as ready.
pub(super) fn github_health(service: &Configured, durable: bool) -> Result<String> {
    let ready = service.kind.health;
    if durable {
        return Ok(ready.to_string());
    }
    let ready = if ready.contains("||") {
        format!("{{ {ready}; }}")
    } else {
        ready.to_string()
    };
    let relax = relax(service.kind, &service.env)?;
    Ok(format!(
        "{ready} && {{ [ -f {DONE} ] || {{ {relax} && touch {DONE}; }}; }}"
    ))
}

/// The commands that turn `kind`'s durability off while it runs. Written for the options'
/// double quotes, so they hold none.
fn relax(kind: &Kind, env: &BTreeMap<String, String>) -> Result<String> {
    Ok(match kind.name {
        // Over the socket as the image's superuser, which `POSTGRES_USER` names. `PGPASSWORD`
        // comes from the container, for an `initdb` that asks local logins for one; the shell
        // expands it after parsing, so any password works. `ALTER SYSTEM` can't share a
        // transaction, so each statement is its own `-c`, and `ON_ERROR_STOP` makes a failed one
        // fail `psql`.
        "postgres" => {
            let user = env.get("POSTGRES_USER").map_or("postgres", String::as_str);
            let statements: String = POSTGRES
                .iter()
                .map(|(name, value)| format!(" -c 'ALTER SYSTEM SET {name} = {value}'"))
                .collect();
            format!(
                "PGPASSWORD=$POSTGRES_PASSWORD psql -q -v ON_ERROR_STOP=1 -U {user} -d postgres{statements} -c 'SELECT pg_reload_conf()' >/dev/null"
            )
        }
        // As root over the socket: `SET GLOBAL` needs privileges `MYSQL_USER` doesn't get.
        // MariaDB from 11.0 has only `mariadb`, MySQL only `mysql`.
        "mysql" => {
            let password = mysql_root_password(env)?;
            let settings: Vec<String> = MYSQL
                .iter()
                .map(|(name, value)| format!("GLOBAL {name} = {value}"))
                .collect();
            format!(
                "client=$(command -v mariadb || command -v mysql) && $client -uroot --password={password} -e 'SET {}'",
                settings.join(", ")
            )
        }
        // `redis-cli` exits 0 on an error reply, so each reply is checked.
        "redis" => ["save ''", "appendonly no"]
            .iter()
            .map(|setting| {
                format!(
                    "redis-cli -h 127.0.0.1 -p {} config set {setting} | grep -qx OK",
                    kind.port
                )
            })
            .collect::<Vec<_>>()
            .join(" && "),
        other => unreachable!("no durability settings for `{other}`"),
    })
}

/// The root password the health check logs in to MySQL or MariaDB with: MariaDB's
/// `MARIADB_ROOT_PASSWORD` over `MYSQL_ROOT_PASSWORD`, as its image reads them. It's written into
/// the check, so it's kept to characters that need no quoting.
fn mysql_root_password(env: &BTreeMap<String, String>) -> Result<&str> {
    let set = |key: &str| env.get(key).map(String::as_str).filter(|v| !v.is_empty());
    for key in [
        "MYSQL_RANDOM_ROOT_PASSWORD",
        "MARIADB_RANDOM_ROOT_PASSWORD",
        "MARIADB_ROOT_PASSWORD_HASH",
    ] {
        if set(key).is_some() {
            bail!(
                "`env` sets `{key}`, so the module can't log in as root to turn off the server's flush on every commit; remove it, or set `durable: true`"
            );
        }
    }
    let (key, password) = match set("MARIADB_ROOT_PASSWORD") {
        Some(password) => ("MARIADB_ROOT_PASSWORD", password),
        None => (
            "MYSQL_ROOT_PASSWORD",
            set("MYSQL_ROOT_PASSWORD").unwrap_or(""),
        ),
    };
    if password.is_empty()
        || !(password.chars()).all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        bail!(
            "`{key}` must be letters, digits, `.`, `_` or `-`: the health check logs in as root with it to turn off the server's flush on every commit; or set `durable: true`"
        );
    }
    Ok(password)
}
