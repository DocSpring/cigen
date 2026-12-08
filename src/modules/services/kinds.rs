//! The services the module knows: each one's official image, port, default environment, health
//! check and the variables a job connects with.
use anyhow::{Result, bail};
use std::collections::BTreeMap;

pub struct Kind {
    /// The parameter, and the service's default name.
    pub name: &'static str,
    /// The official image on Docker Hub, which a `version` tags.
    pub image: &'static str,
    pub port: u16,
    /// Environment the module sets unless `env` sets it.
    pub defaults: &'static [(&'static str, &'static str)],
    /// Run inside the service container. It checks over TCP, which the official images open
    /// only once their init scripts are done, never their socket, which is up during init.
    pub health: &'static str,
    pub database: bool,
}

pub const KINDS: &[Kind] = &[
    Kind {
        name: "postgres",
        image: "postgres",
        port: 5432,
        defaults: &[("POSTGRES_PASSWORD", "postgres")],
        health: "pg_isready -h 127.0.0.1 -p 5432",
        database: true,
    },
    Kind {
        name: "redis",
        image: "redis",
        port: 6379,
        defaults: &[],
        health: "redis-cli -h 127.0.0.1 -p 6379 ping",
        database: false,
    },
    Kind {
        name: "mysql",
        image: "mysql",
        port: 3306,
        defaults: &[("MYSQL_DATABASE", "test"), ("MYSQL_ROOT_PASSWORD", "mysql")],
        health: "mariadb-admin ping -h 127.0.0.1 -P 3306 --silent || mysqladmin ping -h 127.0.0.1 -P 3306 --silent",
        database: true,
    },
];

impl Kind {
    /// The variables a job connects with, for a service at `host` and `port` (shell words such
    /// as `$host`). `DATABASE_URL` is left to the caller, which sets it only when one database
    /// is configured. A Postgres password may hold any printable character: `quote` writes it
    /// for the shell line that sets the variable, and the URL holds it percent-encoded.
    pub fn exports(
        &self,
        env: &BTreeMap<String, String>,
        host: &str,
        port: &str,
        quote: &dyn Fn(&str) -> String,
    ) -> Result<Vec<(String, String)>> {
        let get = |key: &str| env.get(key).map(String::as_str);
        let vars = match self.name {
            "postgres" => {
                let user = credential("POSTGRES_USER", get("POSTGRES_USER").unwrap_or("postgres"))?;
                let password =
                    password("POSTGRES_PASSWORD", get("POSTGRES_PASSWORD").unwrap_or(""))?;
                let database = credential("POSTGRES_DB", get("POSTGRES_DB").unwrap_or(user))?;
                vec![
                    ("PGHOST", host.to_string()),
                    ("PGPORT", port.to_string()),
                    ("PGUSER", user.to_string()),
                    ("PGPASSWORD", quote(password)),
                    ("PGDATABASE", database.to_string()),
                    (
                        "DATABASE_URL",
                        format!(
                            "postgres://{user}:{}@{host}:{port}/{database}",
                            percent_encoded(password)
                        ),
                    ),
                ]
            }
            "mysql" => {
                let (user, password, database) = mysql_login(env)?;
                vec![
                    ("MYSQL_HOST", host.to_string()),
                    ("MYSQL_TCP_PORT", port.to_string()),
                    (
                        "DATABASE_URL",
                        format!("mysql://{user}:{password}@{host}:{port}/{database}"),
                    ),
                ]
            }
            "redis" => vec![
                ("REDIS_HOST", host.to_string()),
                ("REDIS_PORT", port.to_string()),
                ("REDIS_URL", format!("redis://{host}:{port}")),
            ],
            other => unreachable!("no exports for `{other}`"),
        };
        Ok(vars
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect())
    }

    /// A client options file for the job's home directory, as `(file name, contents)`. The
    /// `mysql` client takes no user from the environment (it logs in as the OS user), so the
    /// module writes `~/.my.cnf`. The database goes under `[mysql]`: other clients, such as
    /// `mysqladmin`, reject a `database` option under `[client]`.
    pub fn client_config(
        &self,
        env: &BTreeMap<String, String>,
        host: &str,
        port: &str,
    ) -> Result<Option<(&'static str, String)>> {
        if self.name != "mysql" {
            return Ok(None);
        }
        let (user, password, database) = mysql_login(env)?;
        Ok(Some((
            ".my.cnf",
            format!(
                "[client]\nuser={user}\npassword={password}\nhost={host}\nport={port}\n[mysql]\ndatabase={database}\n"
            ),
        )))
    }
}

/// The user, password and database a job logs in to MySQL with: `MYSQL_USER` with
/// `MYSQL_PASSWORD` when `env` sets them, else root.
fn mysql_login(env: &BTreeMap<String, String>) -> Result<(&str, &str, &str)> {
    let get = |key: &str| env.get(key).map(String::as_str);
    let (user, password) = match get("MYSQL_USER") {
        Some(user) => {
            let Some(password) = get("MYSQL_PASSWORD") else {
                bail!("`env` sets `MYSQL_USER` without `MYSQL_PASSWORD`; set both");
            };
            (user, password)
        }
        None => ("root", get("MYSQL_ROOT_PASSWORD").unwrap_or("")),
    };
    Ok((
        credential("MYSQL_USER", user)?,
        credential("MYSQL_PASSWORD", password)?,
        credential("MYSQL_DATABASE", get("MYSQL_DATABASE").unwrap_or(""))?,
    ))
}

/// A user, password or database name goes into `DATABASE_URL` and a shell line, so it's kept
/// to characters neither needs to escape. These are throwaway test credentials.
fn credential<'a>(key: &str, value: &'a str) -> Result<&'a str> {
    if value.is_empty()
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        bail!(
            "`{key}: {value}` must be letters, digits, `.`, `_` or `-`: the module puts it in `DATABASE_URL` and the job's environment"
        );
    }
    Ok(value)
}

/// A Postgres password: any printable characters, which the module percent-encodes in
/// `DATABASE_URL` and quotes in the shell line that sets `PGPASSWORD`. Not a line break or
/// another control character, which no environment line holds, nor whitespace beyond ASCII's
/// (U+2028 and U+2029, which the YAML writer breaks the line at and parsers read differently),
/// nor `${{`, which GitHub Actions reads as an expression, nor `<<`, which CircleCI reads as a
/// parameter.
fn password<'a>(key: &str, value: &'a str) -> Result<&'a str> {
    if value.is_empty()
        || (value.chars()).any(|c| c.is_control() || (c.is_whitespace() && !c.is_ascii()))
    {
        bail!(
            "`{key}` must be a non-empty password on one line, with no control characters and no spaces but ASCII's"
        );
    }
    if value.contains("${{") || value.contains("<<") {
        bail!(
            "`{key}` holds `${{{{` or `<<`, which GitHub Actions or CircleCI reads as its own syntax in the generated config; choose another test password"
        );
    }
    Ok(value)
}

/// `value` percent-encoded for a URL's user information: every byte but the unreserved
/// characters (letters, digits, `-`, `.`, `_`, `~`) as `%XX`.
pub(super) fn percent_encoded(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}
