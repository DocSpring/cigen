//! The registry lookup (OCI distribution spec 1.1): a manifest `HEAD`, and on a `401` a token
//! from the Bearer challenge's realm and a second `HEAD`. With a login (#952) the token request
//! sends it as HTTP Basic, and a registry that asks for Basic itself gets it on the `HEAD`;
//! without one the token is anonymous.

use super::super::TIMEOUT;
use super::login::Login;
use super::reference::ImageRef;
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;

/// What a manifest HEAD accepts: a multi-platform image's index (OCI, or Docker's manifest list),
/// or a single image's manifest. A multi-platform tag resolves to its index's digest, which
/// changes when any platform's image does.
const ACCEPT: &str = "application/vnd.oci.image.index.v1+json, \
                      application/vnd.docker.distribution.manifest.list.v2+json, \
                      application/vnd.oci.image.manifest.v1+json, \
                      application/vnd.docker.distribution.manifest.v2+json";

/// A `WWW-Authenticate: Bearer` challenge's parameters (`realm`, `service`, `scope`), or `None`
/// for any other scheme. A value is quoted, and may hold commas (`scope="repository:a:pull,push"`).
pub(super) fn bearer_challenge(header: &str) -> Option<BTreeMap<String, String>> {
    let (scheme, rest) = header.trim().split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let mut params = BTreeMap::new();
    let mut chars = rest.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| *c == ',' || c.is_whitespace()) {
            chars.next();
        }
        let key: String = std::iter::from_fn(|| chars.next_if(|c| *c != '=')).collect();
        if key.is_empty() || chars.next() != Some('=') {
            break;
        }
        let value: String = if chars.peek() == Some(&'"') {
            chars.next();
            let mut value = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => value.extend(chars.next()),
                    '"' => break,
                    c => value.push(c),
                }
            }
            value
        } else {
            std::iter::from_fn(|| chars.next_if(|c| *c != ',')).collect()
        };
        params.insert(key.trim().to_ascii_lowercase(), value);
    }
    params.contains_key("realm").then_some(params)
}

/// The token in a token service's answer: `token`, or OAuth's `access_token`.
pub(super) fn token_from(json: &str) -> Result<String> {
    let value: serde_json::Value =
        serde_json::from_str(json).context("the token service's answer isn't JSON")?;
    ["token", "access_token"]
        .iter()
        .find_map(|key| value.get(key).and_then(|token| token.as_str()))
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .context("the token service's answer has no token")
}

/// The digest `image`'s tag points to now. Over IPv4 first: many hosts, CI runners among them,
/// have an IPv6 route that drops traffic, and a connection over it would use up the whole
/// timeout before an IPv4 address got a turn. Only if IPv4 can't connect is it tried again
/// over any address.
pub(super) fn lookup(image: &ImageRef, login: Option<&Login>) -> Result<String> {
    match lookup_over(image, login, ureq::config::IpFamily::Ipv4Only) {
        Err(error) if unreachable(&error) => lookup_over(image, login, ureq::config::IpFamily::Any)
            .with_context(|| format!("over IPv4 too: {error:#}")),
        result => result,
    }
}

/// The error is a connection that couldn't be made (no address, refused, timed out), not an
/// answer from the registry.
fn unreachable(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<ureq::Error>(),
            Some(ureq::Error::Io(_) | ureq::Error::Timeout(_) | ureq::Error::HostNotFound)
        )
    })
}

fn lookup_over(
    image: &ImageRef,
    login: Option<&Login>,
    family: ureq::config::IpFamily,
) -> Result<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .ip_family(family)
        // A redirect never carries the login on, to that host or any other.
        .redirect_auth_headers(ureq::config::RedirectAuthHeaders::Never)
        .build()
        .into();
    let url = format!(
        "{}/v2/{}/manifests/{}",
        image.base_url(),
        image.name,
        image.tag
    );
    let basic = login.map(|login| {
        use base64::Engine;
        let pair = format!("{}:{}", login.username, login.password);
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(pair)
        )
    });
    let head = |authorization: Option<&str>| {
        let mut request = agent.head(&url).header("Accept", ACCEPT);
        if let Some(authorization) = authorization {
            request = request.header("Authorization", authorization);
        }
        request.call().with_context(|| format!("asking {url}"))
    };
    let mut response = head(None)?;
    if response.status() == 401 {
        let header = response
            .headers()
            .get("www-authenticate")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_string();
        if let Some(challenge) = bearer_challenge(&header) {
            let mut request = agent.get(&challenge["realm"]);
            for key in ["service", "scope"] {
                if let Some(value) = challenge.get(key) {
                    request = request.query(key, value);
                }
            }
            if let Some(basic) = &basic {
                cleartext_refused(&challenge["realm"])?;
                request = request.header("Authorization", basic);
            }
            let mut answer = request
                .call()
                .with_context(|| format!("asking {} for a token", challenge["realm"]))?;
            if answer.status() != 200 {
                match login {
                    Some(login) => bail!(
                        "the registry refused the login from {} ({})",
                        login.from,
                        answer.status()
                    ),
                    None => bail!(
                        "the registry gives no anonymous token ({}): the image may be private, \
                         and cigen has no login for it",
                        answer.status()
                    ),
                }
            }
            let token = token_from(&answer.body_mut().read_to_string()?)?;
            response = head(Some(&format!("Bearer {token}")))?;
        } else if let (Some(basic), true) = (&basic, is_basic(&header)) {
            cleartext_refused(&url)?;
            response = head(Some(basic))?;
        } else if login.is_none() {
            bail!("the registry wants a login, and cigen has none for it");
        } else {
            bail!("the registry wants a login in a way cigen can't send");
        }
    }
    match response.status().as_u16() {
        200 => response
            .headers()
            .get("docker-content-digest")
            .and_then(|value| value.to_str().ok())
            .filter(|digest| digest.contains(':'))
            .map(str::to_string)
            .context("the registry's answer has no Docker-Content-Digest"),
        401 | 403 => match login {
            Some(login) => bail!("the registry refused the login from {}", login.from),
            None => bail!(
                "the registry refused an anonymous lookup: the image may be private, and cigen has \
                 no login for it"
            ),
        },
        404 => bail!("the registry has no such image or tag"),
        status => bail!("the registry answered {status}"),
    }
}

/// The challenge is HTTP Basic (`WWW-Authenticate: Basic realm="…"`).
fn is_basic(header: &str) -> bool {
    header
        .trim()
        .split_once(' ')
        .map_or(header.trim(), |(scheme, _)| scheme)
        .eq_ignore_ascii_case("basic")
}

/// Refuses to send a login to `url` unless it's `https`, or plain `http` to this machine (a
/// registry on loopback, as Docker allows): over any other `http` the password would cross the
/// network in cleartext. The lookup fails, so the job runs.
fn cleartext_refused(url: &str) -> Result<()> {
    let Some(rest) = url.strip_prefix("http://") else {
        if url.starts_with("https://") {
            return Ok(());
        }
        bail!("cigen sends a login only over https, and the registry's token service is `{url}`");
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = match authority.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next().unwrap_or_default(),
        None => authority.split(':').next().unwrap_or_default(),
    };
    if ["127.0.0.1", "::1", "localhost"].contains(&host.to_ascii_lowercase().as_str()) {
        return Ok(());
    }
    bail!(
        "cigen sends a login only over https, and the registry asks for it over plain http at \
         `{host}`"
    )
}

#[cfg(test)]
mod cleartext_tests {
    use super::cleartext_refused;

    #[test]
    fn a_login_goes_only_over_https_or_to_this_machine() {
        for url in [
            "https://ghcr.io/token",
            "http://127.0.0.1:5000/token",
            "http://localhost/token",
            "http://[::1]:5000/token",
        ] {
            assert!(cleartext_refused(url).is_ok(), "{url}");
        }
        for url in [
            "http://registry.example.com/token",
            "http://127.0.0.1.example.com/token",
            "http://10.0.0.5:5000/token",
            "ftp://registry.example.com/token",
        ] {
            let error = cleartext_refused(url).unwrap_err().to_string();
            assert!(error.contains("only over https"), "{url}: {error}");
        }
        let error = cleartext_refused("http://registry.example.com:8080/token")
            .unwrap_err()
            .to_string();
        assert!(error.contains("`registry.example.com`"), "{error}");
    }
}
