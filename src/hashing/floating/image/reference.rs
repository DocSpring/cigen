//! An image reference as Docker reads it: the registry, the repository and the tag.

use anyhow::{Result, bail};

/// Docker Hub's registry, for a reference that names none (`rust:latest`).
pub(super) const DOCKER_HUB: &str = "registry-1.docker.io";

/// Other names Docker gives Docker Hub's registry, all served from `registry-1.docker.io`.
pub(super) const DOCKER_HUB_ALIASES: [&str; 3] =
    ["docker.io", "index.docker.io", "registry.hub.docker.com"];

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
    /// `reference` as Docker reads it, or `None` if it names a digest (`…@sha256:<64 hex>`),
    /// which is exact already. A first component with a `.` or `:`, or `localhost`, is the
    /// registry; otherwise it's Docker Hub (as are `docker.io` and its other names), where a
    /// one-part name is under `library/`. No tag is `latest`.
    pub fn parse(reference: &str) -> Result<Option<Self>> {
        let reference = reference.trim();
        if let Some((_, digest)) = reference.split_once('@') {
            let exact = digest
                .strip_prefix("sha256:")
                .is_some_and(|hex| hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()));
            if !exact {
                bail!(
                    "`{reference}` names a digest cigen can't read: use `@sha256:<64 hex digits>`"
                );
            }
            return Ok(None);
        }
        let (registry, rest) = match reference.split_once('/') {
            Some((first, rest)) if DOCKER_HUB_ALIASES.contains(&first) => {
                (DOCKER_HUB.to_string(), rest)
            }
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

    /// For a reference pinned by both tag and digest (`app:1.4@sha256:…`), the tag's reference
    /// (`app:1.4`), as parsed, and the pinned digest. `None` for any other reference, a digest
    /// alone (`app@sha256:…`) included.
    pub fn tag_and_digest(reference: &str) -> Option<(String, Self, String)> {
        if !matches!(Self::parse(reference), Ok(None)) {
            return None;
        }
        let (tagged, digest) = reference.trim().split_once('@')?;
        let last = tagged.rsplit('/').next().unwrap_or_default();
        if !last.contains(':') {
            return None;
        }
        let image = Self::parse(tagged).ok()??;
        Some((tagged.to_string(), image, digest.to_string()))
    }

    /// The registry's base URL: `http` for one on this machine, as Docker reaches it.
    pub(super) fn base_url(&self) -> String {
        let host = self.registry.split(':').next().unwrap_or_default();
        let scheme = if ["localhost", "127.0.0.1"].contains(&host) {
            "http"
        } else {
            "https"
        };
        format!("{scheme}://{}", self.registry)
    }
}
