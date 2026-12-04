//! A container image's tag (`rust:latest`, `postgres:17`), resolved to the digest its registry
//! gives now, so a job reruns when the tag moves to a new image (OCI distribution spec 1.1):
//!
//! 1. `HEAD /v2/<name>/manifests/<tag>`, accepting an image index, a manifest list or a single
//!    manifest; the digest is the `Docker-Content-Digest` header.
//! 2. A `401` names a token service (`WWW-Authenticate: Bearer realm=…,service=…,scope=…`);
//!    cigen asks it for an anonymous token and repeats the HEAD. Docker Hub and GHCR give a
//!    public image one without credentials, and Docker Hub doesn't count a HEAD as a pull.
//!
//! A tag that can't be resolved (no network, a private image, a missing tag) hashes a value used
//! once, so the job runs. Each reference is looked up once per process.

use super::{Resolution, Source, TIMEOUT, fetch, fixed, unresolved};
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// What a manifest HEAD accepts: a multi-platform image's index (OCI, or Docker's manifest list),
/// or a single image's manifest. A multi-platform tag resolves to its index's digest, which
/// changes when any platform's image does.
const ACCEPT: &str = "application/vnd.oci.image.index.v1+json, \
                      application/vnd.docker.distribution.manifest.list.v2+json, \
                      application/vnd.oci.image.manifest.v1+json, \
                      application/vnd.docker.distribution.manifest.v2+json";

/// Docker Hub's registry, for a reference that names none (`rust:latest`).
const DOCKER_HUB: &str = "registry-1.docker.io";

/// A tagged image reference, as Docker reads one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRef {
    /// The registry's host, with its port if it has one (`ghcr.io`, `127.0.0.1:5000`).
    pub registry: String,
    /// The repository (`library/rust`, `jqlang/jq`).
    pub name: String,
    pub tag: String,
}

impl ImageRef {
    /// `reference` as Docker reads it, or `None` if it names a digest (`…@sha256:…`), which is
    /// exact already. A first component with a `.` or `:`, or `localhost`, is the registry;
    /// otherwise it's Docker Hub, where a one-part name is under `library/`. No tag is `latest`.
    pub fn parse(reference: &str) -> Result<Option<Self>> {
        let reference = reference.trim();
        if reference.contains('@') {
            return Ok(None);
        }
        let (registry, rest) = match reference.split_once('/') {
            Some((first, rest)) if first.contains(['.', ':']) || first == "localhost" => {
                (first.to_string(), rest)
            }
            _ => (DOCKER_HUB.to_string(), reference),
        };
        let (path, tag) = match rest.rsplit_once(':') {
            Some((path, tag)) if !tag.contains('/') => (path, tag),
            _ => (rest, "latest"),
        };
        let valid_path = !path.is_empty()
            && path.split('/').all(|part| {
                !part.is_empty()
                    && part
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c))
            });
        let valid_tag = !tag.is_empty()
            && tag.len() <= 128
            && tag
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
        if !valid_path || !valid_tag {
            bail!("`{reference}` isn't an image reference cigen can read");
        }
        let name = if registry == DOCKER_HUB && !path.contains('/') {
            format!("library/{path}")
        } else {
            path.to_string()
        };
        Ok(Some(Self {
            registry,
            name,
            tag: tag.to_string(),
        }))
    }

    /// The registry's base URL: `http` for one on this machine, as Docker reaches it.
    fn base_url(&self) -> String {
        let host = self.registry.split(':').next().unwrap_or_default();
        let scheme = if ["localhost", "127.0.0.1"].contains(&host) {
            "http"
        } else {
            "https"
        };
        format!("{scheme}://{}", self.registry)
    }
}

/// A `WWW-Authenticate: Bearer` challenge's parameters (`realm`, `service`, `scope`), or `None`
/// for any other scheme. A value is quoted, and may hold commas (`scope="repository:a:pull,push"`).
pub fn bearer_challenge(header: &str) -> Option<BTreeMap<String, String>> {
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
pub fn token_from(json: &str) -> Result<String> {
    let value: serde_json::Value =
        serde_json::from_str(json).context("the token service's answer isn't JSON")?;
    ["token", "access_token"]
        .iter()
        .find_map(|key| value.get(key).and_then(|token| token.as_str()))
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .context("the token service's answer has no token")
}

/// The digest `image`'s tag points to now.
fn lookup(image: &ImageRef) -> Result<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into();
    let url = format!(
        "{}/v2/{}/manifests/{}",
        image.base_url(),
        image.name,
        image.tag
    );
    let head = |token: Option<&str>| {
        let mut request = agent.head(&url).header("Accept", ACCEPT);
        if let Some(token) = token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        request.call().with_context(|| format!("asking {url}"))
    };
    let mut response = head(None)?;
    if response.status() == 401 {
        let challenge = response
            .headers()
            .get("www-authenticate")
            .and_then(|value| value.to_str().ok())
            .and_then(bearer_challenge)
            .context("the registry wants credentials, which cigen doesn't send")?;
        let mut request = agent.get(&challenge["realm"]);
        for key in ["service", "scope"] {
            if let Some(value) = challenge.get(key) {
                request = request.query(key, value);
            }
        }
        let mut answer = request
            .call()
            .with_context(|| format!("asking {} for a token", challenge["realm"]))?;
        if answer.status() != 200 {
            bail!(
                "the registry gives no anonymous token ({}): the image may be private",
                answer.status()
            );
        }
        let token = token_from(&answer.body_mut().read_to_string()?)?;
        response = head(Some(&token))?;
    }
    match response.status().as_u16() {
        200 => response
            .headers()
            .get("docker-content-digest")
            .and_then(|value| value.to_str().ok())
            .filter(|digest| digest.contains(':'))
            .map(str::to_string)
            .context("the registry's answer has no Docker-Content-Digest"),
        401 | 403 => bail!("the registry refused an anonymous lookup: the image may be private"),
        404 => bail!("the registry has no such image or tag"),
        status => bail!("the registry answered {status}"),
    }
}

/// Each reference's lookup, once per process: a plan hashes many jobs, and a job's services can
/// share an image.
static LOOKUPS: Mutex<BTreeMap<String, std::result::Result<String, String>>> =
    Mutex::new(BTreeMap::new());

/// A `file://` JSON object of reference → digest that stands in for every registry (tests, or a
/// machine with no registry access). `"*"` is the digest of any reference it doesn't list.
const DIGESTS_VAR: &str = "CIGEN_IMAGE_DIGESTS";

fn from_digests_file(url: &str, reference: &str) -> Result<String> {
    let path = url
        .strip_prefix("file://")
        .with_context(|| format!("`{DIGESTS_VAR}` must be a file:// URL, got `{url}`"))?;
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
    let digests: BTreeMap<String, String> = serde_json::from_str(&text)
        .with_context(|| format!("{path} isn't a JSON object of digests"))?;
    digests
        .get(reference)
        .or_else(|| digests.get("*"))
        .cloned()
        .with_context(|| format!("{path} has no digest for `{reference}`"))
}

fn cached(reference: &str, image: &ImageRef) -> std::result::Result<String, String> {
    if let Some(url) = std::env::var(DIGESTS_VAR)
        .ok()
        .filter(|url| !url.is_empty())
    {
        return from_digests_file(&url, reference).map_err(|error| format!("{error:#}"));
    }
    if let Some(known) = LOOKUPS.lock().unwrap().get(reference) {
        return known.clone();
    }
    let looked_up = lookup(image).map_err(|error| format!("{error:#}"));
    LOOKUPS
        .lock()
        .unwrap()
        .insert(reference.to_string(), looked_up.clone());
    looked_up
}

/// The digest `reference`'s tag points to, from `source`. Replay can't resolve one as of a date
/// (no registry keeps a tag's history), so under `AsOf` it's used once unless the replay assumes
/// image tags never change.
pub(super) fn resolve(reference: &str, source: &Source) -> Resolution {
    let name = format!("image `{reference}`");
    let image = match ImageRef::parse(reference) {
        Ok(Some(image)) => image,
        // A digest is exact: hashing the reference is enough.
        Ok(None) => {
            return Resolution {
                value: reference.to_string(),
                described: format!("{name}, pinned by digest"),
                release: None,
            };
        }
        Err(error) => return unresolved(&name, &format!("{error:#}")),
    };
    match source {
        Source::Live => match cached(reference, &image) {
            Ok(digest) => Resolution {
                value: digest.clone(),
                described: format!("{name} ({digest}, the digest its registry gives now)"),
                release: None,
            },
            Err(error) => {
                let resolution = unresolved(
                    &name,
                    &format!(
                        "{error}; pin it by digest (`{reference}@sha256:…`) to let the job skip"
                    ),
                );
                eprintln!("warning: {}", resolution.described);
                resolution
            }
        },
        Source::AsOf { channels, .. } if channels.assume_fixed_images() => fixed(&name),
        Source::AsOf { .. } => unresolved(
            &name,
            "replay can't know the digest a tag had at a past commit",
        ),
        Source::Fixed { .. } => fixed(&name),
    }
}

/// Docker Hub's API, which replay asks when a tag was last pushed (overridable for tests).
const HUB_API_VAR: &str = "CIGEN_DOCKER_HUB_API";

/// When Docker Hub last pushed `reference`'s tag, as its API gives it (`2026-11-30T…Z`), or
/// `None` for an image on another registry, which keeps no such date. No registry keeps a tag's
/// history, so this is the only sign a tag moved: a date after a replay's first commit.
pub fn docker_hub_last_pushed(reference: &str) -> Result<Option<String>> {
    let Some(image) = ImageRef::parse(reference)? else {
        return Ok(None);
    };
    if image.registry != DOCKER_HUB {
        return Ok(None);
    }
    let (namespace, repository) = image
        .name
        .split_once('/')
        .context("a Docker Hub image has a namespace")?;
    let json = fetch(
        HUB_API_VAR,
        "https://hub.docker.com",
        &format!(
            "v2/namespaces/{namespace}/repositories/{repository}/tags/{}",
            image.tag
        ),
        TIMEOUT,
    )?;
    let value: serde_json::Value =
        serde_json::from_str(&json).context("Docker Hub's answer isn't JSON")?;
    Ok(["tag_last_pushed", "last_updated"]
        .iter()
        .find_map(|key| value.get(key).and_then(|date| date.as_str()))
        .map(str::to_string))
}

#[cfg(test)]
mod tests;
