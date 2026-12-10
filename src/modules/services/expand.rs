//! What the services module adds on each provider.
//!
//! - **GitHub Actions** starts service containers before the job's steps and waits for their
//!   health checks. A container job reaches a service by its name at its own port; a job on
//!   the runner reaches it on `127.0.0.1` at the host port Docker picked. The step that sets
//!   the connection variables chooses between them from the `job` context, so it's right
//!   whichever way the job runs.
//! - **CircleCI** runs services as secondary images beside the job's image, sharing its
//!   network, with no health checks: a step waits until each port accepts connections.
//!
//! The host is `127.0.0.1`, not `localhost`, which the MySQL client takes to mean its socket.
use super::{Configured, Services, durability};
use crate::modules::steps::{run, run_with_env};
use crate::modules::{Expansion, Service};
use anyhow::{Result, bail};
use std::collections::BTreeMap;

/// How long a service gets to become ready: GitHub's retries times its interval, and the
/// seconds the CircleCI step waits.
const HEALTH_RETRIES: u32 = 30;
const HEALTH_INTERVAL_SECONDS: u32 = 2;
const WAIT_SECONDS: u32 = HEALTH_RETRIES * HEALTH_INTERVAL_SECONDS;

impl Services {
    pub(super) fn github(&self) -> Result<Expansion> {
        let mut services = BTreeMap::new();
        // Each service's host and port reach the script through the step's `env`, and every
        // variable goes to `$GITHUB_ENV` in one write (ShellCheck's SC2129, #584).
        let mut env = BTreeMap::new();
        let mut exports = String::new();
        let mut script = String::new();
        for (index, service) in self.services.iter().enumerate() {
            let (name, port) = (&service.name, service.kind.port);
            services.insert(
                name.clone(),
                Service {
                    image: service.image.clone(),
                    environment: service.env.clone(),
                    // `port: default` publishes the port as itself; otherwise Docker picks one.
                    ports: vec![if service.default_port {
                        format!("{port}:{port}")
                    } else {
                        port.to_string()
                    }],
                    credentials: service.credentials.clone(),
                    options: Some(format!(
                        "--health-cmd \"{}\" --health-interval {HEALTH_INTERVAL_SECONDS}s --health-timeout 5s --health-retries {HEALTH_RETRIES}",
                        service.kind.health
                    )),
                    command: durability::github_command(service.kind, self.durable),
                },
            );
            if !service.variables {
                continue;
            }
            let (host_var, port_var) =
                (format!("CIGEN_HOST_{index}"), format!("CIGEN_PORT_{index}"));
            env.insert(
                host_var.clone(),
                format!("${{{{ job.container.id && '{name}' || '127.0.0.1' }}}}"),
            );
            env.insert(
                port_var.clone(),
                format!(
                    "${{{{ job.container.id && '{port}' || job.services.{name}.ports['{port}'] }}}}"
                ),
            );
            let (host, port) = (format!("${{{host_var}}}"), format!("${{{port_var}}}"));
            for (key, value) in self.exports(service, &host, &port, &double_quoted)? {
                // `printf`, not `echo`: a container job's `sh` may be dash, whose `echo`
                // expands backslashes (`\n` would end the line and start another).
                exports.push_str(&format!("  printf '%s\\n' \"{key}={value}\"\n"));
            }
            if let Some((file, contents)) =
                service.kind.client_config(&service.env, &host, &port)?
            {
                script.push_str(&write_home_file(file, &contents));
            }
        }
        if !exports.is_empty() {
            script = format!("{{\n{exports}}} >> \"$GITHUB_ENV\"\n{script}");
        }
        // With `variables: false` on every service there's nothing to set.
        let before = if script.is_empty() {
            Vec::new()
        } else {
            vec![run_with_env("Connect to the job's services", env, script)]
        };
        Ok(Expansion {
            before,
            after: Vec::new(),
            services,
            ..Default::default()
        })
    }

    pub(super) fn circleci(&self) -> Result<Expansion> {
        if !self.has_image {
            bail!(
                "on CircleCI, services run beside the job's own container, so the job needs an `image` (such as `cimg/base:current`)"
            );
        }
        let mut services = BTreeMap::new();
        let mut ports = Vec::new();
        let mut exports = String::new();
        for service in &self.services {
            let port = service.kind.port.to_string();
            services.insert(
                service.name.clone(),
                Service {
                    image: service.image.clone(),
                    environment: service.env.clone(),
                    ports: Vec::new(),
                    options: None,
                    command: durability::circleci_command(service.kind, self.durable),
                    credentials: service.credentials.clone(),
                },
            );
            ports.push(port.clone());
            if !service.variables {
                continue;
            }
            for (key, value) in self.exports(service, "127.0.0.1", &port, &in_bash_env)? {
                exports.push_str(&format!(
                    "printf '%s\\n' 'export {key}={value}' >> \"$BASH_ENV\"\n"
                ));
            }
            if let Some((file, contents)) =
                service
                    .kind
                    .client_config(&service.env, "127.0.0.1", &port)?
            {
                exports.push_str(&write_home_file(file, &contents));
            }
        }
        let script = format!(
            "command -v bash >/dev/null || {{ echo \"Waiting for the job's services needs bash in the job's image\" >&2; exit 1; }}\n\
             for port in {ports}; do\n  \
               tries=0\n  \
               until bash -c \"exec 3<>/dev/tcp/127.0.0.1/$port\" 2>/dev/null; do\n    \
                 tries=$((tries + 1))\n    \
                 if [ \"$tries\" -ge {WAIT_SECONDS} ]; then\n      \
                   echo \"Nothing accepted connections on port $port within {WAIT_SECONDS} seconds; the service's output is in the job's 'Spin up environment' step\" >&2\n      \
                   exit 1\n    \
                 fi\n    \
                 sleep 1\n  \
               done\n\
             done\n\
             {exports}",
            ports = ports.join(" "),
        );
        Ok(Expansion {
            before: vec![run("Wait for the job's services", script)],
            after: Vec::new(),
            services,
            ..Default::default()
        })
    }

    /// The service's connection variables. The database URL only when it's the one database,
    /// in the variable `database_url` names (`DATABASE_URL`), and not with `database_url: false`.
    fn exports(
        &self,
        service: &Configured,
        host: &str,
        port: &str,
        quote: &dyn Fn(&str) -> String,
    ) -> Result<Vec<(String, String)>> {
        let databases = self
            .services
            .iter()
            .filter(|service| service.kind.database && service.variables)
            .count();
        let mut vars = service.kind.exports(&service.env, host, port, quote)?;
        match &self.database_url {
            Some(name) if databases == 1 => {
                for (key, _) in &mut vars {
                    if key == "DATABASE_URL" {
                        key.clone_from(name);
                    }
                }
            }
            _ => vars.retain(|(key, _)| key != "DATABASE_URL"),
        }
        Ok(vars)
    }
}

/// A shell line that writes `contents` to `file` in the job's home directory. Each line is
/// double-quoted, so shell words such as `$host` expand; the module's values need no escaping.
/// It's `printf` rather than a heredoc because CircleCI reads `<<` as a parameter.
fn write_home_file(file: &str, contents: &str) -> String {
    let lines: Vec<String> = contents.lines().map(|line| format!("\"{line}\"")).collect();
    format!("printf '%s\\n' {} > \"$HOME/{file}\"\n", lines.join(" "))
}

/// A value inside the double quotes of `printf '%s\n' "KEY=value" >> "$GITHUB_ENV"`, written as
/// is.
fn double_quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if matches!(c, '\\' | '"' | '$' | '`') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A value inside `printf '%s\n' 'export KEY=value' >> "$BASH_ENV"`, which bash reads again when it
/// sources the file: double-quoted for that read, with each `'` closing and reopening the
/// single quotes around it.
fn in_bash_env(value: &str) -> String {
    if (value.chars()).all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        return value.to_string();
    }
    format!("\"{}\"", double_quoted(value)).replace('\'', "'\\''")
}
