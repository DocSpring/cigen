//! Whether a job runs in a container on GitHub Actions. The GitHub provider decides `runs-on` and
//! `container:` with these, and modules decide their steps' shell with them: in a container job
//! a run step with no `shell:` runs `sh` in the container, and one with `shell: bash` fails where
//! the image has no bash (alpine, busybox).
use super::Job;
use serde_yaml::Value;

/// A job's `image` is a container image, not a runner label: it isn't empty or an expression
/// (`${{ matrix.os }}`, passed through as `runs-on`), and it has a `:` or `/` (`ubuntu:24.04`) or
/// names no runner OS. A runner label never contains `:` or `/`. A runner vendor's label reads as
/// the GitHub label it mirrors (`depot-ubuntu-24.04`, [`super::vendor_labels`]).
pub fn is_container_image(image: &str) -> bool {
    let image = image.trim();
    if image.is_empty() || image.starts_with("${{") {
        return false;
    }
    // A vendor's label, even one cigen doesn't know, is a runner label.
    let Some(image) = super::vendor_labels::github_label(image) else {
        return false;
    };
    let is_runner_label = !image.contains([':', '/'])
        && ["ubuntu", "macos", "windows"]
            .iter()
            .any(|os| image.starts_with(os));
    !is_runner_label
}

impl Job {
    /// The job runs in a container on GitHub Actions: its `github:` keys set `container:`, or
    /// they set no `runs-on` and its `image` is a container image.
    pub fn runs_in_github_container(&self) -> bool {
        let github = self.github.as_ref();
        let has = |key: &str| github.is_some_and(|keys| keys.contains_key(Value::from(key)));
        has("container") || (!has("runs-on") && is_container_image(&self.image))
    }
}

#[cfg(test)]
mod tests {
    use super::is_container_image;
    use crate::schema::Job;

    fn job(yaml: &str) -> Job {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn images_and_runner_labels() {
        for image in [
            "rust:latest",
            "alpine",
            "ghcr.io/org/image",
            "ubuntu:24.04",
            "depot-ubuntu:24.04",
            "depot/ubuntu",
            "ghcr.io/x/depot-ubuntu",
        ] {
            assert!(is_container_image(image), "{image}");
        }
        for image in [
            "",
            "ubuntu-latest",
            "macos-15",
            "windows-latest",
            "${{ matrix.os }}",
            // Depot's runner labels, read as the GitHub label they mirror.
            "depot-ubuntu-24.04",
            "depot-windows-2025-8",
            "depot-macos-15",
            // One Depot doesn't document is still a runner label, not an image.
            "depot-macos-13",
        ] {
            assert!(!is_container_image(image), "{image}");
        }
    }

    #[test]
    fn github_keys_override_the_image() {
        assert!(job("image: alpine:3.20\nsteps: []").runs_in_github_container());
        assert!(!job("image: ubuntu-latest\nsteps: []").runs_in_github_container());
        let container = "image: ubuntu-latest\ngithub:\n  container: alpine\nsteps: []";
        assert!(job(container).runs_in_github_container());
        let runs_on = "image: alpine:3.20\ngithub:\n  runs-on: self-hosted\nsteps: []";
        assert!(!job(runs_on).runs_in_github_container());
    }
}
