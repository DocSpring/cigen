//! Cache key templates: `{{ checksum "file" }}`, `{{ .Branch }}`, `{{ .Revision }}`,
//! `{{ .Environment.NAME }}`, `{{ epoch }}` and `{{ arch }}`. Anything else is an error.

use super::paths::JobDirs;
use anyhow::{Context as _, Result, bail};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub struct Context<'a> {
    pub branch: &'a str,
    pub revision: &'a str,
    /// CircleCI's own variables and the project's: what `.Environment` sees.
    pub env: &'a BTreeMap<String, String>,
    pub dirs: JobDirs<'a>,
    /// Seconds since the epoch, for `{{ epoch }}`.
    pub epoch: i64,
}

pub fn render(template: &str, ctx: &Context) -> Result<String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after.find("}}").context("unclosed `{{`")?;
        out.push_str(&expand(after[..end].trim(), ctx)?);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

fn expand(expression: &str, ctx: &Context) -> Result<String> {
    if let Some(argument) = expression.strip_prefix("checksum ") {
        let file = argument.trim().trim_matches('"');
        let path = ctx.dirs.resolve(file, "the checksum file")?;
        let bytes = std::fs::read(&path)
            .with_context(|| format!("mockci can't read `{file}` for `{{{{ checksum }}}}`"))?;
        return Ok(base64::engine::general_purpose::STANDARD.encode(Sha256::digest(&bytes)));
    }
    if let Some(name) = expression.strip_prefix(".Environment.") {
        return ctx.env.get(name).cloned().with_context(|| {
            format!(
                "`{{{{ .Environment.{name} }}}}`: CircleCI renders only its own variables and the project's here (not a job's or an image's `environment:`), and `{name}` isn't one, so the key would hold `<no value>`"
            )
        });
    }
    Ok(match expression {
        ".Branch" => ctx.branch.to_string(),
        ".Revision" => ctx.revision.to_string(),
        "epoch" => ctx.epoch.to_string(),
        "arch" => arch(),
        other => bail!("mockci doesn't model `{{{{ {other} }}}}` in cache keys"),
    })
}

/// What CircleCI renders for `{{ arch }}`: the runner's OS and CPU (`arch1-linux-amd64-6_85`).
/// mockci runs every job on the host, so it's the host's, and the same for every job.
fn arch() -> String {
    arch_of(std::env::consts::OS, std::env::consts::ARCH)
}

/// `{{ arch }}` for an OS and CPU as Rust names them; CircleCI names the CPUs as Docker does.
fn arch_of(os: &str, cpu: &str) -> String {
    let cpu = match cpu {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("arch1-{os}-{cpu}")
}

#[cfg(test)]
mod arch_tests {
    use super::*;

    #[test]
    fn arch_names_the_os_and_the_cpu_as_circleci_does() {
        assert_eq!(arch_of("linux", "x86_64"), "arch1-linux-amd64");
        assert_eq!(arch_of("linux", "aarch64"), "arch1-linux-arm64");
        assert_eq!(arch_of("macos", "aarch64"), "arch1-macos-arm64");
        assert_eq!(
            arch(),
            arch_of(std::env::consts::OS, std::env::consts::ARCH)
        );
    }
}
