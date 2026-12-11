//! A job whose checkout goes to a subdirectory (`checkout: { path: src }`) runs a local action
//! through it: `uses: ./src/.github/actions/up` is the project's `.github/actions/up` (#682,
//! #693). Every reader of a local action maps it here, so the inputs reader, the hash's walk and
//! the artifact check read the same directory.

use crate::schema::Job;

/// Where `job`'s checkout puts the project, relative to the workspace (`src`), or `None` when
/// it's the workspace itself. A checkout of another repository is `None` too: its actions aren't
/// the project's. So is a path that leaves the workspace (`/abs`, `../x`, `a/../b`), which this
/// mapping doesn't follow: a local action under it is read as written.
pub(crate) fn checkout_dir(job: &Job) -> Option<String> {
    let checkout = job.checkout.as_ref()?;
    let text = |key: &str| checkout.get(key).and_then(serde_yaml::Value::as_str);
    if text("repository").is_some() {
        return None;
    }
    let path = text("path")?.trim();
    if path.starts_with('/') || path.split('/').any(|part| part == "..") {
        return None;
    }
    let path = path.trim_start_matches("./").trim_end_matches('/');
    (!path.is_empty()).then(|| path.to_string())
}

/// The local action `uses` as a path in the project, under the checkout directory `dir`:
/// `./src/x` under `src` is `./x`. Anything else is left as written.
pub(crate) fn in_checkout(uses: &str, dir: Option<&str>) -> String {
    let local = uses.trim();
    let Some(dir) = dir else {
        return local.to_string();
    };
    match local
        .strip_prefix("./")
        .and_then(|rest| rest.strip_prefix(dir))
    {
        Some(rest) if rest.starts_with('/') => format!(".{rest}"),
        _ => local.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{checkout_dir, in_checkout};

    fn dir(path: &str) -> Option<String> {
        let job: crate::schema::Job =
            serde_yaml::from_str(&format!("checkout: {{ path: '{path}' }}\nsteps: []\n")).unwrap();
        checkout_dir(&job)
    }

    #[test]
    fn a_checkout_path_that_leaves_the_workspace_maps_nothing() {
        assert_eq!(dir("src"), Some("src".to_string()));
        assert_eq!(dir("./a/b/"), Some("a/b".to_string()));
        for path in ["/abs", "../x", "a/../b", "./.."] {
            assert_eq!(dir(path), None, "{path}");
        }
    }

    #[test]
    fn a_local_action_under_the_checkout_is_the_projects() {
        let src = Some("src");
        assert_eq!(
            in_checkout("./src/.github/actions/up", src),
            "./.github/actions/up"
        );
        assert_eq!(in_checkout(" ./src/a ", src), "./a");
        assert_eq!(in_checkout("./srcx/a", src), "./srcx/a");
        assert_eq!(in_checkout("./other/a", src), "./other/a");
        assert_eq!(in_checkout("./a/b/x", Some("a/b")), "./x");
        assert_eq!(in_checkout("./src/a", None), "./src/a");
        assert_eq!(in_checkout("owner/repo@v1", src), "owner/repo@v1");
    }
}
