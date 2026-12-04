//! Cache key templates: `{{ checksum "file" }}`, `{{ .Branch }}`, `{{ .Revision }}`,
//! `{{ .Environment.NAME }}` and `{{ epoch }}`. Anything else is an error.

use anyhow::{Context as _, Result, bail};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

pub struct Context<'a> {
    pub branch: &'a str,
    pub revision: &'a str,
    pub env: &'a BTreeMap<String, String>,
    pub working_directory: &'a Path,
    pub home: &'a Path,
    /// The job's own `/tmp`.
    pub tmp: &'a Path,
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
        let path = match file.strip_prefix("~/") {
            Some(rest) => ctx.home.join(rest),
            None if file.starts_with("/tmp/") => ctx.tmp.join(&file[5..]),
            None if file.starts_with('/') => {
                bail!(
                    "mockci runs steps on the host, so it can't checksum the absolute path `{file}`"
                )
            }
            None => ctx.working_directory.join(file),
        };
        let bytes = std::fs::read(&path)
            .with_context(|| format!("mockci can't read `{file}` for `{{{{ checksum }}}}`"))?;
        return Ok(base64::engine::general_purpose::STANDARD.encode(Sha256::digest(&bytes)));
    }
    if let Some(name) = expression.strip_prefix(".Environment.") {
        return Ok(ctx.env.get(name).cloned().unwrap_or_default());
    }
    Ok(match expression {
        ".Branch" => ctx.branch.to_string(),
        ".Revision" => ctx.revision.to_string(),
        "epoch" => ctx.epoch.to_string(),
        other => bail!("mockci doesn't model `{{{{ {other} }}}}` in cache keys"),
    })
}
