//! An OIDC token for the HTTP store. A GitHub Actions job with `id-token: write` gets
//! `ACTIONS_ID_TOKEN_REQUEST_URL` and `ACTIONS_ID_TOKEN_REQUEST_TOKEN`, and trades them for an ID
//! token minted for an audience. Fork pull requests get neither. A CircleCI job asks
//! `circleci run oidc get --v3 --aud cigen` for a V3 token; a fork build gets none.

use anyhow::{Context, Result, bail};
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The audience the store accepts tokens for.
pub const AUDIENCE: &str = "cigen";

/// The run's OIDC token for `AUDIENCE`, or `None` when the job has no token request (no
/// `id-token: write`, or a fork pull request). An error is a request that failed.
pub fn github_oidc_token(timeout: Duration) -> Result<Option<String>> {
    let (Ok(url), Ok(request_token)) = (
        std::env::var("ACTIONS_ID_TOKEN_REQUEST_URL"),
        std::env::var("ACTIONS_ID_TOKEN_REQUEST_TOKEN"),
    ) else {
        return Ok(None);
    };
    request_oidc_token(&url, &request_token, timeout).map(Some)
}

/// Trades a token request (`ACTIONS_ID_TOKEN_REQUEST_URL` and its bearer token) for an ID token
/// minted for `AUDIENCE`.
pub fn request_oidc_token(url: &str, request_token: &str, timeout: Duration) -> Result<String> {
    let separator = if url.contains('?') { '&' } else { '?' };
    let url = format!("{url}{separator}audience={AUDIENCE}");
    let mut response = super::http::agent(timeout, false)
        .get(&url)
        .header("Authorization", &format!("bearer {request_token}"))
        .call()
        .context("requesting the run's OIDC token")?;
    let status = response.status().as_u16();
    if status != 200 {
        bail!("the OIDC token request answered {status}");
    }
    let body: serde_json::Value = serde_json::from_reader(response.body_mut().as_reader())
        .context("reading the run's OIDC token")?;
    match body["value"].as_str() {
        Some(token) if !token.is_empty() => Ok(token.to_string()),
        _ => bail!("the OIDC token response has no `value`"),
    }
}

/// The CircleCI job's V3 OIDC token for `AUDIENCE`, from `circleci run oidc get`, within
/// `timeout`. An error when the command is missing, fails (a fork build gets no token), runs out
/// of time or prints no token.
pub fn circleci_oidc_token(timeout: Duration) -> Result<String> {
    let mut child = Command::new("circleci")
        .args(["run", "oidc", "get", "--v3", "--aud", AUDIENCE])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("running `circleci run oidc get`")?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            bail!("`circleci run oidc get` took over {timeout:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut output = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        stdout.read_to_string(&mut output)?;
    }
    if !status.success() {
        let mut error = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = stderr.read_to_string(&mut error);
        }
        bail!(
            "`circleci run oidc get` failed ({status}): {}",
            error.trim()
        );
    }
    let token = output.trim();
    if token.is_empty() || token.contains(char::is_whitespace) {
        bail!("`circleci run oidc get` printed no token");
    }
    Ok(token.to_string())
}
