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
    get(&format!("{}/{path}", base.trim_end_matches('/')), timeout)
}

/// The text at the URL in `url_var`, else `default`: for a list whose URL has a query string
/// (Go's), where `url_var` names the whole URL (a `file://` path in tests).
pub(crate) fn fetch_url(url_var: &str, default: &str, timeout: Duration) -> Result<String> {
    get(
        &std::env::var(url_var).unwrap_or_else(|_| default.to_string()),
        timeout,
    )
}

pub(crate) fn get(url: &str, timeout: Duration) -> Result<String> {
    if let Some(local) = url.strip_prefix("file://") {
        return std::fs::read_to_string(local).with_context(|| format!("reading {url}"));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .build()
        .into();
    let mut response = agent
        .get(url)
        .call()
        .with_context(|| format!("fetching {url}"))?;
    response
        .body_mut()
        .read_to_string()
        .with_context(|| format!("reading {url}"))
}
