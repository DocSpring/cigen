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

mod reference;
mod registry;

use reference::DOCKER_HUB;
pub use reference::ImageRef;
use registry::lookup;
#[cfg(test)]
use registry::{bearer_challenge, token_from};

use super::{Resolution, Source, TIMEOUT, fetch, fixed, unresolved};
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::sync::Mutex;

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
