//! Command inputs (#242): a job's hash covers what a command prints, so a value that moves
//! without a commit (today's date, another project's latest release) reruns the job. Like a
//! floating toolchain (`super::floating`):
//!
//! - Each distinct command runs once per process, so a plan that hashes many jobs runs it once.
//! - Under a plan, the job hashes what the plan's run printed (`CIGEN_COMMAND_OUTPUTS`), so its
//!   hash matches its plan's, and its steps get the value the hash covers.
//! - A failed run (a non-zero exit, no output, a timeout, too much output, a command that can't
//!   start) hashes a value used once, so the job runs, with a warning. Never a default.
//! - Replay can't know a command's past output: by default the job runs on every commit
//!   (`Source::AsOf`), and `--assume-fixed-commands` or `--no-resolve` treat it as fixed.

mod planned;
mod run;

pub use planned::{
    Handed, ran_a_command_itself, take_resolved_command_outputs, with_planned_command_outputs,
};
pub use run::MAX_OUTPUT;

use super::floating::{Source, current_source, unresolved};
use crate::schema::CommandInput;
use run::{Failed, Ran};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

/// A `file://` JSON object of command text → output that stands in for running the commands
/// (tests). `"*"` is the output of any command it doesn't list.
pub const STAND_IN_VAR: &str = "CIGEN_COMMAND_OUTPUTS_FILE";

/// Each distinct command's run, once per process, by [`key`]: the same text with another
/// timeout runs again, so each job hashes what its own config would run.
static RUNS: Mutex<BTreeMap<String, Result<Ran, Failed>>> = Mutex::new(BTreeMap::new());

/// The most a command input with `name:` may print. Its output travels to the job through the
/// plan's job outputs, which GitHub caps (1 MB each, and in total per job), so a bigger one is
/// a failure: the job runs. An unnamed input hands on only its digest, and may print
/// [`MAX_OUTPUT`].
pub const MAX_NAMED_OUTPUT: usize = 64 * 1024;

/// What identifies a command input's run, in this process and in a plan's hand-off: its
/// timeout and its text (`"5s date -u +%F"`). Two inputs with the same text and another timeout
/// can end differently (one times out), so they're run and handed on apart.
pub fn key(input: &CommandInput) -> String {
    format!("{}s {}", input.timeout_secs(), input.command)
}
/// One line per command this process ran, in order, for the plan's step summary.
static SUMMARY: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// What a command input resolved to.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    /// What's hashed: the output's SHA-256, or a value used once
    pub value: String,
    /// How `cigen explain` describes it: never the output itself
    pub described: String,
    /// For an input with `name:`, what its variable holds: the output without one trailing
    /// newline, or nothing when the command failed
    pub env: Option<String>,
}

/// The lines describing each command this process ran, for the plan's step summary.
pub fn command_summary() -> Vec<String> {
    SUMMARY.lock().unwrap().clone()
}

/// What `input` resolves to now, from the thread's source, running it from `dir` if need be.
pub(in crate::hashing) fn resolve(input: &CommandInput, dir: &Path) -> Resolved {
    let text = &input.command;
    let name = format!("command `{text}`");
    match current_source() {
        Source::Live => live(input, dir, &name),
        Source::AsOf { channels, .. } if channels.assume_fixed_commands() => fixed(&name),
        Source::AsOf { .. } => used_once(
            input,
            &name,
            "replay can't know what a command printed at a past commit",
        ),
        Source::Fixed { .. } => fixed(&name),
    }
}

fn fixed(name: &str) -> Resolved {
    Resolved {
        value: "not run".to_string(),
        described: format!("{name}, not run (its output counts as never changing)"),
        env: None,
    }
}

/// A value used once, for a command that gave none: the job runs, and its variable is empty.
fn used_once(input: &CommandInput, name: &str, reason: &str) -> Resolved {
    let resolution = unresolved(name, reason);
    Resolved {
        value: resolution.value,
        described: resolution.described,
        env: input.name.as_ref().map(|_| String::new()),
    }
}

fn live(input: &CommandInput, dir: &Path, name: &str) -> Resolved {
    let text = &input.command;
    let key = key(input);
    if let Some(handed) = planned::planned(&key) {
        if let Some(reason) = &handed.failed {
            planned::note(&key, handed.clone(), false);
            return used_once(input, name, &format!("the plan's run failed: {reason}"));
        }
        if let Some(sha256) = handed.sha256.clone().filter(|sha| is_sha256(sha)) {
            let value = handed
                .value
                .as_deref()
                .filter(|value| digest(value.as_bytes()) == sha256);
            if input.name.is_none() || value.is_some() {
                let env = input.name.as_ref().and(value).map(variable);
                planned::note(&key, handed.clone(), false);
                return Resolved {
                    described: format!(
                        "{name} as the plan ran it (output sha256 {sha256}, {} bytes)",
                        handed.bytes.unwrap_or_default()
                    ),
                    value: sha256,
                    env,
                };
            }
        }
    }
    if planned::planning() {
        let message = format!(
            "the plan handed this job command outputs, but not those of `{text}` with its timeout of {} s, so the job runs it itself, and its hash can differ from the plan's",
            input.timeout_secs()
        );
        crate::report::warn(
            "unplanned_command",
            message.clone(),
            format!("warning: {message}"),
        );
    }
    let outcome = cached(input, dir);
    let outcome = outcome.and_then(|ran| match &input.name {
        Some(variable) if ran.stdout.len() > MAX_NAMED_OUTPUT => Err(Failed {
            reason: format!(
                "it printed {} bytes, over the 64 KiB a command input with `name: {variable}` \
                 may print: its output travels to the job through the plan's job outputs, which \
                 GitHub caps",
                ran.stdout.len()
            ),
            duration: ran.duration,
        }),
        Some(variable) if text_for_env(&ran.stdout).is_none() => Err(Failed {
            reason: format!(
                "its output isn't text an environment variable can hold (`name: {variable}`)"
            ),
            duration: ran.duration,
        }),
        _ => Ok(ran),
    });
    match outcome {
        Ok(ran) => {
            let sha256 = digest(&ran.stdout);
            let value = input
                .name
                .as_ref()
                .and_then(|_| text_for_env(&ran.stdout).map(str::to_string));
            planned::note(
                &key,
                Handed {
                    sha256: Some(sha256.clone()),
                    bytes: Some(ran.stdout.len()),
                    value: value.clone(),
                    failed: None,
                },
                true,
            );
            Resolved {
                described: format!("{name} ({})", ran_line(&ran)),
                value: sha256,
                env: value.as_deref().map(variable),
            }
        }
        Err(failed) => {
            planned::note(
                &key,
                Handed {
                    failed: Some(failed.reason.clone()),
                    ..Handed::default()
                },
                true,
            );
            let resolution = used_once(input, name, &failed_line(&failed));
            crate::report::warn(
                "command_input_failed",
                resolution.described.clone(),
                format!("warning: {}", resolution.described),
            );
            resolution
        }
    }
}

/// The command's run: from the stand-in file if one is set, else once per process.
fn cached(input: &CommandInput, dir: &Path) -> Result<Ran, Failed> {
    let text = &input.command;
    if let Some(url) = std::env::var(STAND_IN_VAR)
        .ok()
        .filter(|url| !url.is_empty())
    {
        return stand_in(&url, text);
    }
    let key = key(input);
    if let Some(known) = RUNS.lock().unwrap().get(&key) {
        return known.clone();
    }
    let timeout = input.timeout_secs();
    let ran = run::run(text, Duration::from_secs(timeout), dir);
    let line = match &ran {
        Ok(ran) => format!("`{text}` (timeout {timeout} s): {}", ran_line(ran)),
        Err(failed) => format!(
            "`{text}` (timeout {timeout} s): failed, {}",
            failed_line(failed)
        ),
    };
    SUMMARY.lock().unwrap().push(line);
    RUNS.lock().unwrap().insert(key, ran.clone());
    ran
}

fn stand_in(url: &str, text: &str) -> Result<Ran, Failed> {
    let failed = |reason: String| Failed {
        reason,
        duration: Duration::ZERO,
    };
    let path = url.strip_prefix("file://").ok_or_else(|| {
        failed(format!(
            "`{STAND_IN_VAR}` must be a file:// URL, got `{url}`"
        ))
    })?;
    let json = std::fs::read_to_string(path)
        .map_err(|error| failed(format!("reading {path}: {error}")))?;
    let outputs: BTreeMap<String, String> = serde_json::from_str(&json)
        .map_err(|error| failed(format!("{path} isn't a JSON object of outputs: {error}")))?;
    let output = outputs
        .get(text)
        .or_else(|| outputs.get("*"))
        .ok_or_else(|| failed(format!("{path} has no output for it")))?;
    if output.is_empty() {
        return Err(failed("it printed nothing".to_string()));
    }
    Ok(Ran {
        stdout: output.as_bytes().to_vec(),
        duration: Duration::ZERO,
    })
}

fn ran_line(ran: &Ran) -> String {
    format!(
        "exit 0, output sha256 {}, {} bytes, {} ms",
        digest(&ran.stdout),
        ran.stdout.len(),
        ran.duration.as_millis()
    )
}

fn failed_line(failed: &Failed) -> String {
    format!(
        "{}, after {} ms",
        failed.reason,
        failed.duration.as_millis()
    )
}

/// The output as an environment variable can hold it: UTF-8 with no NUL.
fn text_for_env(output: &[u8]) -> Option<&str> {
    std::str::from_utf8(output)
        .ok()
        .filter(|text| !text.contains('\0'))
}

/// The variable's value: the output without one trailing newline.
fn variable(output: &str) -> String {
    output.strip_suffix('\n').unwrap_or(output).to_string()
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests;
