//! One run of `cigen-starlark`: the version check, then its requests answered until it's done.
//! Every request is recorded ([`Reads`]), so cigen knows what the config was built from.

use super::protocol::{Answer, Failure, FromEvaluator, PROTOCOL, ToEvaluator};
use super::{Evaluation, Reads, Registration, repo};
use crate::config::code::ErrorCode;
use crate::config::error::ConfigError;
use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

pub(super) fn run(
    binary: &Path,
    dir: &Path,
    entries: &[String],
    timeout: Duration,
) -> Result<Evaluation, ConfigError> {
    let fail = |message: String| ConfigError::new(ErrorCode::StarlarkError, message);
    // stderr is cigen's, for `print`. The environment is the platform's minimum: the
    // evaluator reads nothing from it, and cigen's may hold secrets.
    let mut command = Command::new(binary);
    command
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    if cfg!(windows) {
        // Windows' own libraries need it to start a process.
        if let Some(root) = std::env::var_os("SYSTEMROOT") {
            command.env("SYSTEMROOT", root);
        }
    }
    let mut child = command
        .spawn()
        .map_err(|error| fail(format!("can't start {}: {error}", binary.display())))?;
    let result = converse(&mut child, binary, dir, entries, timeout);
    drop(child.stdin.take());
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait();
    match result {
        Ok(evaluation) => Ok(evaluation),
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
    /// What the `.star` files did wrong, or an evaluator cigen refuses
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
    /// The evaluator's lines, read on a thread of their own so a wait can time out
    lines: Receiver<std::io::Result<String>>,
    timeout: Duration,
}

impl Pipe {
    fn send(&mut self, message: &ToEvaluator) -> Result<()> {
        serde_json::to_writer(&mut self.input, message)?;
        self.input.write_all(b"\n")?;
        self.input.flush()?;
        Ok(())
    }

    fn receive(&mut self) -> Result<FromEvaluator, Stop> {
        let line = match self.lines.recv_timeout(self.timeout) {
            Ok(line) => line.context("can't read its output")?,
            Err(RecvTimeoutError::Disconnected) => {
                return Err(anyhow::anyhow!("it closed its output").into());
            }
            Err(RecvTimeoutError::Timeout) => {
                return Err(Stop::Config(
                    ConfigError::new(
                        ErrorCode::StarlarkError,
                        format!(
                            "cigen-starlark sent nothing for {} seconds, so cigen stopped it",
                            self.timeout.as_secs()
                        ),
                    )
                    .suggest(
                        "Evaluating `.star` files takes well under a second; one that takes this \
                         long is stuck. Run it again, and if it stops here again, report it with \
                         the `.star` files.",
                    ),
                ));
            }
        };
        serde_json::from_str(&line)
            .with_context(|| {
                let shown: String = line.trim_end().chars().take(200).collect();
                format!("it sent `{shown}`, which isn't a cigen-starlark message")
            })
            .map_err(Stop::from)
    }
}

/// The child's output, a line at a time, on a channel.
fn lines(child: &mut Child) -> Result<Receiver<std::io::Result<String>>> {
    let mut output = BufReader::new(child.stdout.take().context("no stdout")?);
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        loop {
            let mut line = String::new();
            match output.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    if send.send(Ok(line)).is_err() {
                        break;
                    }
                }
                Err(error) => {
                    let _ = send.send(Err(error));
                    break;
                }
            }
        }
    });
    Ok(receive)
}

fn converse(
    child: &mut Child,
    binary: &Path,
    dir: &Path,
    entries: &[String],
    timeout: Duration,
) -> Result<Evaluation, Stop> {
    let mut pipe = Pipe {
        input: child.stdin.take().context("no stdin")?,
        lines: lines(child)?,
        timeout,
    };
    check_hello(pipe.receive()?, binary)?;
    pipe.send(&ToEvaluator::Evaluate { entries })?;
    let project = match dir.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let mut reads = Reads::default();
    loop {
        let answer = match pipe.receive()? {
            FromEvaluator::ReadStar { file } => star_file(dir, &file).map(|text| {
                reads.star_files.insert(file, digest(&text));
                Answer::Text(text)
            }),
            FromEvaluator::RepoRead { path } => repo::read(project, &path).map(|text| {
                reads.files.insert(repo::normal(&path), digest(&text));
                Answer::Text(text)
            }),
            FromEvaluator::RepoExists { path } => repo::exists(project, &path).map(|found| {
                reads.exists.insert(repo::normal(&path), found);
                Answer::Bool(found)
            }),
            FromEvaluator::RepoGlob { pattern } => repo::glob(project, &pattern).map(|files| {
                reads.globs.insert(pattern, files.clone());
                Answer::Paths(files)
            }),
            FromEvaluator::YamlDecode { text } => yaml_decode(&text).map(Answer::Yaml),
            FromEvaluator::Done {
                registrations,
                ticks,
            } => {
                tracing::debug!(ticks, "evaluated the .star files of {}", dir.display());
                let registrations = registrations
                    .into_iter()
                    .map(|registration| registration_from(dir, registration))
                    .collect::<Result<_>>()?;
                return Ok(Evaluation {
                    registrations,
                    reads,
                });
            }
            FromEvaluator::Failed(failure) => return Err(failed(dir, failure)),
            FromEvaluator::Hello { .. } => {
                return Err(anyhow::anyhow!("it said hello twice").into());
            }
        };
        let sent = pipe.send(&match answer {
            Ok(value) => ToEvaluator::Ok(value),
            Err(error) => ToEvaluator::Error(format!("{error:#}")),
        });
        // The evaluator may have stopped while a long answer was on its way (a step past its
        // memory ceiling answers `failed` and exits), closing the pipe: its `failed` says why.
        if let Err(error) = sent {
            return Err(match pipe.receive() {
                Ok(FromEvaluator::Failed(failure)) => failed(dir, failure),
                _ => error.into(),
            });
        }
    }
}

/// The evaluator's `failed`, as cigen reports it, at the `.star` file and line.
fn failed(dir: &Path, failure: Failure) -> Stop {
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
    Stop::Config(error)
}

fn digest(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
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
    let message = if version == ours {
        format!(
            "{} is cigen-starlark {version} speaking protocol {protocol}, and cigen {ours} speaks \
             protocol {PROTOCOL}: the two ship together, so one of them was built from other source",
            binary.display()
        )
    } else {
        format!(
            "{} is cigen-starlark {version}, and this is cigen {ours}: the two ship together, \
             and cigen runs only its own version",
            binary.display()
        )
    };
    Err(Stop::Config(
        ConfigError::new(ErrorCode::StarlarkError, message).suggest(format!(
            "Reinstall cigen {ours} from its release archive (install.sh installs both), or set \
             CIGEN_PLUGIN_DIR to the directory holding cigen-starlark {ours}."
        )),
    ))
}

/// `file` (from `dir`, `/` between parts) as a path under `dir`: a `.star` file, with no part
/// that leaves it.
fn star_path(dir: &Path, file: &str) -> Result<PathBuf> {
    if !file.ends_with(".star") {
        bail!("`{file}` isn't a `.star` file");
    }
    let mut path = dir.to_path_buf();
    for component in Path::new(file).components() {
        let Component::Normal(part) = component else {
            bail!("`{file}` isn't a path inside {}", dir.display());
        };
        path.push(part);
    }
    Ok(path)
}

/// The text of the `.star` file at `file`, read through no link.
fn star_file(dir: &Path, file: &str) -> Result<String> {
    let full = star_path(dir, file)?;
    let mut path = dir.to_path_buf();
    for part in full.strip_prefix(dir).unwrap_or(&full).components() {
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

/// `text` read the way cigen reads a `.yml` config file: the same parser and settings, so
/// duplicate keys are refused as they are there.
fn yaml_decode(text: &str) -> Result<serde_yaml::Value> {
    let value = crate::config::layout::parse_yaml(text, Path::new("yaml.decode"))
        .map_err(|error| anyhow::anyhow!("{}", error.message))?;
    // Config files refuse a key that isn't a string (`non_string_key`), and the evaluator reads
    // JSON, which would turn `1:` or `true:` into a string: refuse it here too, at any depth.
    if let Some(key) = non_string_key(&value) {
        bail!("config keys must be strings, found {key:?}: quote the key in the YAML");
    }
    Ok(value)
}

/// The first mapping key in `value` that isn't a string, depth first.
fn non_string_key(value: &serde_yaml::Value) -> Option<&serde_yaml::Value> {
    match value {
        serde_yaml::Value::Mapping(map) => map.iter().find_map(|(key, item)| {
            if key.is_string() {
                non_string_key(item)
            } else {
                Some(key)
            }
        }),
        serde_yaml::Value::Sequence(items) => items.iter().find_map(non_string_key),
        serde_yaml::Value::Tagged(tagged) => non_string_key(&tagged.value),
        _ => None,
    }
}

fn registration_from(dir: &Path, wire: super::protocol::Registration) -> Result<Registration> {
    let file = star_path(dir, &wire.file).with_context(|| {
        format!(
            "it registered `{}` from outside the config",
            wire.path.join(".")
        )
    })?;
    Ok(Registration {
        path: wire.path,
        value: wire.value,
        file,
        line: wire.line,
    })
}
