//! One GET for a floating pin's release list or manifest, or a `file://` stand-in.

use anyhow::{Context, Result};
use std::time::Duration;

/// The text at `path` under the base URL in `base_var`, else `default`.
pub(crate) fn fetch(
    base_var: &str,
    default: &str,
    path: &str,
    timeout: Duration,
) -> Result<String> {
    let base = std::env::var(base_var).unwrap_or_else(|_| default.to_string());
    let url = format!("{}/{path}", base.trim_end_matches('/'));
    if let Some(local) = url.strip_prefix("file://") {
        return std::fs::read_to_string(local).with_context(|| format!("reading {url}"));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .build()
        .into();
    let mut response = agent
        .get(&url)
        .call()
        .with_context(|| format!("fetching {url}"))?;
    response
        .body_mut()
        .read_to_string()
        .with_context(|| format!("reading {url}"))
}
