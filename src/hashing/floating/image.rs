//! A container image's tag (`rust:latest`, `postgres:17`), resolved to the digest its registry
//! gives now, so a job reruns when the tag moves to a new image (OCI distribution spec 1.1):
//!
//! 1. `HEAD /v2/<name>/manifests/<tag>`, accepting an image index, a manifest list or a single
//!    manifest; the digest is the `Docker-Content-Digest` header.
//! 2. A `401` names a token service (`WWW-Authenticate: Bearer realm=…,service=…,scope=…`);
//!    cigen asks it for a token and repeats the HEAD. Docker Hub and GHCR give a public image
//!    one without credentials, and Docker Hub doesn't count a HEAD as a pull. A private image's
//!    token takes the login the job pulls it with, or Docker's own (`login.rs`, #952).
//!
//! A tag that can't be resolved (no network, a private image without a login, a missing tag)
//! hashes a value used once, so the job runs. Each reference is looked up once per process.
//!
//! A reference pinned by tag and digest (`app:1.4@sha256:…`) runs the digest, but the tag says
//! which image was meant. Its tag is looked up too: a tag that moved off the pin fails the hash
//! (the pin is stale), and a tag cigen can't look up runs the job, since the pin can't be
//! checked. A digest alone (`app@sha256:…`) is exact and isn't looked up.

mod login;
pub use login::login_variable;
mod reference;
mod registry;

use reference::DOCKER_HUB;
pub use reference::ImageRef;
use registry::lookup;
#[cfg(test)]
use registry::{bearer_challenge, token_from};

use super::{Resolution, Source, TIMEOUT, WrittenLogin, fetch, fixed, unresolved};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

/// Each pin whose tag moved off its digest, said in full, for `cigen hash` to fail on.
static STALE_PINS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// The pins found stale (a tag that moved off its pinned digest) since the last call, which
/// fail the hash: the job would run an image other than the one its tag names.
pub fn take_stale_pins() -> Vec<String> {
    std::mem::take(&mut *STALE_PINS.lock().unwrap())
        .into_iter()
        .collect()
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

/// The `CIGEN_IMAGE_DIGESTS` file's URL, when one stands in for every registry.
fn digests_file() -> Option<String> {
    std::env::var(DIGESTS_VAR)
        .ok()
        .filter(|url| !url.is_empty())
}

fn cached(
    reference: &str,
    image: &ImageRef,
    written: Option<&WrittenLogin>,
) -> std::result::Result<String, String> {
    if let Some(url) = digests_file() {
        return from_digests_file(&url, reference).map_err(|error| format!("{error:#}"));
    }
    // A login can make a lookup that failed without one succeed.
    let key = format!("{reference}\0{}", written.is_some());
    if let Some(known) = LOOKUPS.lock().unwrap().get(&key) {
        return known.clone();
    }
    let (login, unread) = login::find(&image.registry, written);
    let looked_up = lookup(image, login.as_ref()).map_err(|error| match unread {
        Some(why) => format!("{error:#} ({why})"),
        None => format!("{error:#}"),
    });
    LOOKUPS.lock().unwrap().insert(key, looked_up.clone());
    looked_up
}

/// A reference pinned by digest: exact, and checked against its tag when it names one and the
/// hash is live.
fn pinned(
    reference: &str,
    written: Option<&WrittenLogin>,
    source: &Source,
    name: &str,
) -> Resolution {
    let exact = |described: &str| Resolution {
        value: reference.to_string(),
        described: format!("{name}, {described}"),
        release: None,
    };
    let Some((tagged, image, pin)) = ImageRef::tag_and_digest(reference) else {
        return exact("pinned by digest");
    };
    if !matches!(source, Source::Live) {
        return exact("pinned by digest");
    }
    let digest = match digests_file() {
        // A stand-in checks a pin only against a digest it lists for the tag itself, not `*`.
        Some(url) => match from_digests_file(&url, &tagged) {
            Ok(digest) if !listed_as_any(&url, &tagged) => Ok(digest),
            _ => return exact("pinned by digest"),
        },
        None => cached(&tagged, &image, written),
    };
    match digest {
        Ok(digest) if digest == pin => exact("pinned by digest, which its tag still points to"),
        Ok(digest) => {
            STALE_PINS.lock().unwrap().insert(format!(
                "image `{reference}`: its tag `{tagged}` now points to {digest}, not the pinned \
                 {pin}. Update the digest (or the tag) so the two name the same image."
            ));
            unresolved(
                name,
                &format!("its tag now points to {digest}, not the pinned {pin}"),
            )
        }
        Err(error) => {
            let resolution = unresolved(
                name,
                &format!(
                    "cigen can't check that its tag `{tagged}` still points to the pinned digest: \
                     {error}; give the image a login, or pin the digest alone \
                     (`{}@{pin}`)",
                    tagged
                        .rsplit_once(':')
                        .map_or(tagged.as_str(), |(path, _)| path)
                ),
            );
            eprintln!("warning: {}", resolution.described);
            resolution
        }
    }
}

/// The stand-in file gives `reference` only through its `"*"` entry.
fn listed_as_any(url: &str, reference: &str) -> bool {
    let Some(path) = url.strip_prefix("file://") else {
        return true;
    };
    let digests: BTreeMap<String, String> = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    !digests.contains_key(reference)
}

/// The digest `reference`'s tag points to, from `source`. Replay can't resolve one as of a date
/// (no registry keeps a tag's history), so under `AsOf` it's used once unless the replay assumes
/// image tags never change.
pub(super) fn resolve(
    reference: &str,
    written: Option<&WrittenLogin>,
    source: &Source,
) -> Resolution {
    let name = format!("image `{reference}`");
    let image = match ImageRef::parse(reference) {
        Ok(Some(image)) => image,
        // A digest is exact: hashing the reference is enough, once its tag (if any) agrees.
        Ok(None) => return pinned(reference, written, source, &name),
        Err(error) => return unresolved(&name, &format!("{error:#}")),
    };
    match source {
        Source::Live => match cached(reference, &image, written) {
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
