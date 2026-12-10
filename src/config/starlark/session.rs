//! One run of `cigen-starlark`: the version check, then its requests answered until it's done.

use super::protocol::{FromEvaluator, PROTOCOL, ToEvaluator};
use super::{Registration, repo};
use crate::config::code::ErrorCode;
use crate::config::error::ConfigError;
use anyhow::{Context, Result, bail};
use std::io::{BufRead, BufReader, Write};
use std::path::{Component, Path};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

pub(super) fn run(
    binary: &Path,
    dir: &Path,
    entries: &[String],
) -> Result<Vec<Registration>, ConfigError> {
    let fail = |message: String| ConfigError::new(ErrorCode::StarlarkError, message);
    // stderr is cigen's, for `print`.
    let mut child = Command::new(binary)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| fail(format!("can't start {}: {error}", binary.display())))?;
    let result = converse(&mut child, binary, dir, entries);
    drop(child.stdin.take());
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait();
    match result {
        Ok(registrations) => Ok(registrations),
        Err(Stop::Config(error)) => Err(error),
        Err(Stop::Pipe(error)) => {
            let status = status.map_or_else(|error| error.to_string(), |s| s.to_string());
            Err(fail(format!(
                "{} stopped answering ({status}): {error:#}",
                binary.display()
            )))
        }
    }
}

enum Stop {
    /// What the `.star` files did wrong, or a version cigen refuses
    Config(ConfigError),
    /// The pipe broke, or the evaluator sent something cigen can't read
    Pipe(anyhow::Error),
}

impl From<anyhow::Error> for Stop {
    fn from(error: anyhow::Error) -> Self {
        Self::Pipe(error)
    }
}

struct Pipe {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Pipe {
    fn send(&mut self, message: &ToEvaluator) -> Result<()> {
        serde_json::to_writer(&mut self.input, message)?;
        self.input.write_all(b"\n")?;
        self.input.flush()?;
        Ok(())
    }

    fn receive(&mut self) -> Result<FromEvaluator> {
        let mut line = String::new();
        if self.output.read_line(&mut line)? == 0 {
            bail!("it closed its output");
        }
        serde_json::from_str(&line).with_context(|| {
            let shown: String = line.trim_end().chars().take(200).collect();
            format!("it sent `{shown}`, which isn't a cigen-starlark message")
        })
    }
}

fn converse(
    child: &mut Child,
    binary: &Path,
    dir: &Path,
    entries: &[String],
) -> Result<Vec<Registration>, Stop> {
    let mut pipe = Pipe {
        input: child.stdin.take().context("no stdin")?,
        output: BufReader::new(child.stdout.take().context("no stdout")?),
    };
    check_hello(pipe.receive()?, binary)?;
    pipe.send(&ToEvaluator::Evaluate { entries })?;
    let project = match dir.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    loop {
        let answer = match pipe.receive()? {
            FromEvaluator::ReadStar { file } => star_file(dir, &file).map(Into::into),
            FromEvaluator::RepoRead { path } => repo::read(project, &path).map(Into::into),
            FromEvaluator::RepoExists { path } => repo::exists(project, &path).map(Into::into),
            FromEvaluator::RepoGlob { pattern } => repo::glob(project, &pattern).map(Into::into),
            FromEvaluator::YamlDecode { text } => yaml_decode(&text),
            FromEvaluator::Done {
                registrations,
                ticks,
            } => {
                tracing::debug!(ticks, "evaluated the .star files of {}", dir.display());
                return registrations
                    .into_iter()
                    .map(|registration| registration_from(dir, registration).map_err(Stop::from))
                    .collect();
            }
            FromEvaluator::Failed(failure) => {
                let mut error = ConfigError::new(ErrorCode::StarlarkError, failure.message);
                if let Some(file) = failure.file {
                    error = error.in_file(&dir.join(file));
                }
                if let Some(line) = failure.line {
                    error = error.on_line(line);
                }
                if let Some(suggestion) = failure.suggestion {
                    error = error.suggest(suggestion);
                }
                return Err(Stop::Config(error));
            }
            FromEvaluator::Hello { .. } => {
                return Err(anyhow::anyhow!("it said hello twice").into());
            }
        };
        pipe.send(&match answer {
            Ok(value) => ToEvaluator::Ok(value),
            Err(error) => ToEvaluator::Error(format!("{error:#}")),
        })?;
    }
}

/// The evaluator's first message: refused unless it's the same protocol and version as cigen.
fn check_hello(hello: FromEvaluator, binary: &Path) -> Result<(), Stop> {
    let ours = env!("CARGO_PKG_VERSION");
    let FromEvaluator::Hello { protocol, version } = hello else {
        return Err(anyhow::anyhow!("its first message wasn't hello").into());
    };
    if protocol == PROTOCOL && version == ours {
        return Ok(());
    }
    Err(Stop::Config(
        ConfigError::new(
            ErrorCode::StarlarkError,
            format!(
                "{} is cigen-starlark {version}, and this is cigen {ours}: the two ship \
                 together, and cigen runs only its own version",
                binary.display()
            ),
        )
        .suggest(format!(
            "Reinstall cigen {ours} from its release archive (install.sh installs both), or set \
             CIGEN_PLUGIN_DIR to the directory holding cigen-starlark {ours}."
        )),
    ))
}

/// The text of the `.star` file at `file` (from `dir`, `/` between parts), read through no link.
fn star_file(dir: &Path, file: &str) -> Result<String> {
    if !file.ends_with(".star") {
        bail!("`{file}` isn't a `.star` file");
    }
    let mut path = dir.to_path_buf();
    for component in Path::new(file).components() {
        let Component::Normal(part) = component else {
            bail!("`{file}` isn't a path inside {}", dir.display());
        };
        path.push(part);
        if path.symlink_metadata().is_ok_and(|meta| meta.is_symlink()) {
            bail!(
                "`load(\"{file}\")` goes through the link {}: load the file it points to",
                path.display()
            );
        }
    }
    if !path.is_file() {
        bail!("there's no {}", path.display());
    }
    std::fs::read_to_string(&path).with_context(|| format!("can't read {}", path.display()))
}

/// `text` read the way cigen reads a `.yml` config file.
fn yaml_decode(text: &str) -> Result<serde_json::Value> {
    let value = crate::config::layout::parse_yaml(text, Path::new("yaml.decode"))
        .map_err(|error| anyhow::anyhow!("{}", error.message))?;
    serde_json::to_value(&value).context("`yaml.decode`: cigen reads only string keys")
}

fn registration_from(dir: &Path, wire: super::protocol::Registration) -> Result<Registration> {
    Ok(Registration {
        path: wire.path,
        value: serde_yaml::to_value(&wire.value)?,
        file: dir.join(wire.file),
        line: wire.line,
    })
}
