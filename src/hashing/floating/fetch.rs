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

/// The text at `url`, or `None` when there's nothing there (an HTTP 404, a missing `file://`
/// path): for a list that may not exist, where any other failure is still an error.
pub(crate) fn get_if_found(url: &str, timeout: Duration) -> Result<Option<String>> {
    if let Some(local) = url.strip_prefix("file://") {
        return match std::fs::read_to_string(local) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("reading {url}")),
        };
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .build()
        .into();
    match agent.get(url).call() {
        Ok(mut response) => response
            .body_mut()
            .read_to_string()
            .map(Some)
            .with_context(|| format!("reading {url}")),
        Err(ureq::Error::StatusCode(404)) => Ok(None),
        Err(error) => Err(error).with_context(|| format!("fetching {url}")),
    }
}
