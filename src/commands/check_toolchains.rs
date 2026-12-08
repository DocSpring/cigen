//! `cigen check-toolchains`: before a job records its pass, checks that each Rust toolchain it
//! installed is the one its hash covered. The hash covers a channel's manifest as the dist
//! server gave it to `cigen hash`; rustup may have installed from an older one (a CDN or a
//! mirror that lags, or a `rustup update` that only warned), and a pass recorded then would let
//! later runs skip on a toolchain nobody tested. rustup keeps, for each toolchain it installs
//! or updates, the start of the sha256 of the channel manifest it downloaded, in
//! `$RUSTUP_HOME/update-hashes/<channel>-<host>`; the toolchain's own copy of the manifest is
//! rewritten, so its checksum matches nothing on the server.
//!
//! It also fails when an action ref the plan handed the job moved after the plan, or couldn't
//! be checked again, as the hash step found (`Toolchains::actions_moved`).
//!
//! It fails (exit 1) when a toolchain doesn't match or can't be checked, and the generated step
//! then records nothing: the job keeps its result and runs again next time.

use anyhow::{Context, Result};
use clap::Args;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Args)]
pub struct CheckToolchainsArgs {
    /// The file `cigen hash --toolchains` wrote: the job's hash, and each Rust toolchain it
    /// hashed with the checksum of the manifest it hashed. The hash step always writes it, so a
    /// missing or unreadable file fails the check.
    pub file: PathBuf,

    /// The job's hash, as its hash step printed it: the file must hold the same, so one that a
    /// step overwrote (`{}`, or another job's) can't let the job record.
    #[arg(long = "hash", value_name = "HASH")]
    pub hash: String,
}

/// What `cigen hash --toolchains` writes.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Toolchains {
    /// The job's hash.
    pub hash: String,
    /// Each Rust toolchain the job's own modules hashed (`stable`, `stable-aarch64-apple-darwin`),
    /// with the sha256 of the manifest it hashed.
    pub toolchains: BTreeMap<String, String>,
    /// Each action ref the plan handed the job that pointed elsewhere, or couldn't be checked,
    /// when its hash step asked again after the runner downloaded the job's actions: the job
    /// may have run code its hash doesn't cover, so it mustn't record.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions_moved: Vec<String>,
}

/// The shortest `update-hashes` entry taken as a checksum: rustup writes 20 hex digits.
const SHORTEST: usize = 16;

pub fn check_toolchains_command(args: CheckToolchainsArgs) -> Result<bool> {
    // Something removed the file (a step that cleans up), or it isn't what the hash step
    // wrote: what the job hashed is unknown, so it mustn't record.
    let written = match read(&args.file, &args.hash) {
        Ok(written) => written,
        Err(error) => {
            println!(
                "::warning title=cigen check-toolchains::can't tell which Rust toolchains the job's hash covered ({error:#}), so the job's pass isn't recorded, and it runs again next time."
            );
            return Ok(false);
        }
    };
    for moved in &written.actions_moved {
        println!(
            "::warning title=cigen check-toolchains::{moved}, so the job's pass isn't recorded, and it runs again next time."
        );
    }
    if !written.actions_moved.is_empty() {
        return Ok(false);
    }
    let channels = written.toolchains;
    if channels.is_empty() {
        println!("cigen check-toolchains: the job hashed no Rust channel");
        return Ok(true);
    }
    let home = rustup_home();
    let host = std::cell::OnceCell::new();
    let mut all_match = true;
    for (channel, hashed) in &channels {
        let installed =
            installed_checksum(&home, channel, || host.get_or_init(default_host).clone());
        match installed {
            Ok(installed) if hashed.to_ascii_lowercase().starts_with(&installed) => {
                println!(
                    "cigen check-toolchains: Rust `{channel}` is the manifest the job hashed (sha256 {}…)",
                    &hashed[..12.min(hashed.len())]
                );
            }
            Ok(installed) => {
                all_match = false;
                println!(
                    "::warning title=cigen check-toolchains::Rust `{channel}`: the job hashed manifest sha256 {hashed}, but rustup installed from {installed}…, an older or other manifest. So the job's pass isn't recorded, and it runs again next time."
                );
            }
            Err(error) => {
                all_match = false;
                println!(
                    "::warning title=cigen check-toolchains::Rust `{channel}`: can't tell which manifest rustup installed ({error:#}), so the job's pass isn't recorded, and it runs again next time."
                );
            }
        }
    }
    Ok(all_match)
}

/// What `file` holds, if it's the record of the hash `hash`.
fn read(file: &Path, hash: &str) -> Result<Toolchains> {
    let text =
        std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let written: Toolchains =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", file.display()))?;
    if hash.trim().is_empty() || written.hash != hash.trim() {
        anyhow::bail!(
            "{} is the record of hash `{}`, not of this job's hash `{}`",
            file.display(),
            written.hash,
            hash.trim()
        );
    }
    Ok(written)
}

/// `$RUSTUP_HOME`, else `.rustup` in the home directory.
fn rustup_home() -> PathBuf {
    if let Some(home) = std::env::var_os("RUSTUP_HOME").filter(|home| !home.is_empty()) {
        return PathBuf::from(home);
    }
    let home = std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE"))
        .unwrap_or_default();
    PathBuf::from(home).join(".rustup")
}

/// rustup's default host (`x86_64-unknown-linux-gnu`), from `rustup show`.
fn default_host() -> Option<String> {
    let output = std::process::Command::new("rustup")
        .arg("show")
        .output()
        .ok()?;
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("Default host:"))
        .map(|host| host.trim().to_string())
        .filter(|host| !host.is_empty())
}

/// The start of the checksum rustup keeps for `channel`'s toolchain, lowercased. The file is
/// `<channel>-<host>`: when only one file starts with `<channel>-`, it's that one; otherwise
/// the host says which.
fn installed_checksum(
    home: &Path,
    channel: &str,
    host: impl FnOnce() -> Option<String>,
) -> Result<String> {
    let dir = home.join("update-hashes");
    // A toolchain that names its host (`stable-aarch64-apple-darwin`) is its file's name.
    if dir.join(channel).is_file() {
        return read_checksum(&dir.join(channel));
    }
    let prefix = format!("{channel}-");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .with_context(|| format!("no {}", dir.display()))?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with(&prefix))
        .collect();
    names.sort();
    let name = match names.as_slice() {
        [] => anyhow::bail!("no toolchain `{channel}-<host>` in {}", dir.display()),
        [one] => one.clone(),
        _ => {
            let host =
                host().context("several toolchains, and `rustup show` names no default host")?;
            let name = format!("{channel}-{host}");
            if !names.contains(&name) {
                anyhow::bail!("no toolchain `{name}` in {}", dir.display());
            }
            name
        }
    };
    read_checksum(&dir.join(&name))
}

fn read_checksum(path: &Path) -> Result<String> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let checksum = text.trim().to_ascii_lowercase();
    if checksum.len() < SHORTEST || !checksum.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        anyhow::bail!("{} doesn't hold a checksum", path.display());
    }
    Ok(checksum)
}

#[cfg(test)]
mod tests;
