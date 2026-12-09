//! Durability off, unless `durable: true` (#494). A CI container is thrown away after the job,
//! so a server that flushes every commit to disk pays for crash safety nothing ever uses. The
//! settings change only what a crash would lose, never what a query sees.
//!
//! Both providers start each server with the settings as the service's `command` (#541): a list
//! on CircleCI, one string on GitHub. The Postgres and MySQL images' entrypoints (official and
//! `cimg`) pass a command that starts with a flag to the server, so theirs is the flags alone.
//! `cimg/redis` has no entrypoint, so Redis's starts with `redis-server`, which the official
//! Redis and Valkey images' entrypoints run too. GitHub's runner splits the string at spaces and
//! reads `""` as an empty argument (and `''` as two quote characters), checked on a hosted runner
//! with Postgres 17, MySQL 8.4 and 26.10, MariaDB 11.4, Redis 7.4 and Valkey 9
//! (`cigen-dev/services-durability-probe`, branch `command-541`). Start flags also turn off
//! InnoDB's doublewrite buffer, which a running server can't, and need no login, so any root
//! password works.
use super::kinds::Kind;
use crate::modules::ServiceCommand;
use anyhow::{Result, bail};
use serde_yaml::Value;

/// Postgres's settings: no flush on commit or at all, and no whole pages in the log after a
/// checkpoint, which only a torn write in a crash needs.
const POSTGRES: &[(&str, &str)] = &[
    ("fsync", "off"),
    ("synchronous_commit", "off"),
    ("full_page_writes", "off"),
];

/// InnoDB's log written and flushed once a second rather than at each commit, the binary log (on
/// by default in MySQL 8) never flushed by the server, and no doublewrite buffer.
const MYSQL: &[(&str, &str)] = &[
    ("innodb_flush_log_at_trx_commit", "0"),
    ("sync_binlog", "0"),
    ("innodb_doublewrite", "OFF"),
];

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

/// `kind`'s CircleCI command: its arguments as a list. None with `durable: true`.
pub(super) fn circleci_command(kind: &Kind, durable: bool) -> ServiceCommand {
    if durable {
        return ServiceCommand::None;
    }
    ServiceCommand::Args(arguments(kind))
}

/// `kind`'s GitHub command: the same arguments as one string, an empty one written `""`. None
/// with `durable: true`.
pub(super) fn github_command(kind: &Kind, durable: bool) -> ServiceCommand {
    if durable {
        return ServiceCommand::None;
    }
    let words: Vec<String> = arguments(kind)
        .into_iter()
        .map(|argument| {
            // The runner reads no other quoting: an argument holds no space or quote.
            assert!(
                !argument.contains([' ', '"', '\'']),
                "an argument GitHub would split: {argument}"
            );
            if argument.is_empty() {
                "\"\"".to_string()
            } else {
                argument
            }
        })
        .collect();
    ServiceCommand::Line(words.join(" "))
}

/// The arguments that start `kind`'s server with durability off.
fn arguments(kind: &Kind) -> Vec<String> {
    match kind.name {
        "postgres" => POSTGRES
            .iter()
            .flat_map(|(name, value)| ["-c".to_string(), format!("{name}={value}")])
            .collect(),
        "mysql" => MYSQL
            .iter()
            .map(|(name, value)| format!("--{}={value}", name.replace('_', "-")))
            .collect(),
        // The server's name first: `cimg/redis` has no entrypoint, so a command that starts with
        // a flag runs as a program. The official images' entrypoints take either.
        "redis" => ["redis-server", "--save", "", "--appendonly", "no"]
            .map(String::from)
            .to_vec(),
        other => unreachable!("no durability settings for `{other}`"),
    }
}
