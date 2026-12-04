//! Dependency specs, and what each points at in the project.

/// What a dependency spec points at in the project, if anything.
#[derive(Debug, PartialEq)]
pub(super) enum Local<'a> {
    /// Installed as a copy: a tarball or a directory.
    Copied(&'a str),
    /// Installed as a link to a package directory.
    Linked(&'a str),
    /// A file the install reads: a patch, or a script that builds the package.
    File(&'a str),
    /// Yarn's `~/` patch path: relative to the project's root, wherever Yarn finds it.
    FromProjectRoot(&'a str),
}

/// What `spec` points at in the project: none, one, or several (a `patch:` with its patches).
pub(super) fn locals(spec: &str) -> Vec<Local<'_>> {
    let spec = spec.trim();
    if let Some(rest) = spec.strip_prefix("patch:") {
        return patch_locals(rest);
    }
    let local = if let Some(path) = spec.strip_prefix("file:") {
        Local::Copied(path)
    } else if let Some(path) = spec
        .strip_prefix("link:")
        .or_else(|| spec.strip_prefix("portal:"))
    {
        Local::Linked(path)
    } else if let Some(path) = spec.strip_prefix("exec:") {
        Local::File(path)
    } else if spec.starts_with("./") || spec.starts_with("../") || spec.starts_with(['/', '~']) {
        // npm reads a bare path as `file:`. `/` and `~` are outside the project: `resolve`
        // says so.
        Local::Copied(spec)
    } else {
        return Vec::new();
    };
    vec![local]
}

/// `patch:<descriptor>#<path>&<path>::<params>`: the patches, and anything local the patched
/// descriptor points at.
fn patch_locals(rest: &str) -> Vec<Local<'_>> {
    let Some((descriptor, patches)) = rest.split_once('#') else {
        return Vec::new();
    };
    let patches = patches.split_once("::").map_or(patches, |(paths, _)| paths);
    let mut found: Vec<Local> = patches
        .split('&')
        .filter(|path| !path.is_empty() && !path.starts_with("builtin<"))
        .map(|path| match path.strip_prefix("~/") {
            Some(path) => Local::FromProjectRoot(path),
            None => Local::File(path),
        })
        .collect();
    // `name@file:./x` (with `:` written `%3A`, as Yarn does): the descriptor's own target.
    let descriptor = descriptor.strip_prefix('@').unwrap_or(descriptor);
    if let Some((_, range)) = descriptor.split_once('@') {
        for protocol in ["file", "link", "portal", "exec"] {
            for separator in [":", "%3A"] {
                if let Some(path) = range.strip_prefix(&format!("{protocol}{separator}")) {
                    found.extend(locals_with(protocol, path));
                }
            }
        }
    }
    found
}

fn locals_with<'a>(protocol: &str, path: &'a str) -> Option<Local<'a>> {
    match protocol {
        "file" => Some(Local::Copied(path)),
        "link" | "portal" => Some(Local::Linked(path)),
        "exec" => Some(Local::File(path)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_name_what_they_point_at() {
        assert_eq!(locals("file:../lib"), [Local::Copied("../lib")]);
        assert_eq!(locals("./vendor/x.tgz"), [Local::Copied("./vendor/x.tgz")]);
        assert_eq!(locals("link:packages/a"), [Local::Linked("packages/a")]);
        assert_eq!(locals("portal:../b"), [Local::Linked("../b")]);
        assert_eq!(locals("exec:./gen.js"), [Local::File("./gen.js")]);
        assert_eq!(
            locals(
                "patch:lodash@npm%3A4.17.21#./patches/a.patch&~/b.patch::version=4.17.21&hash=abc"
            ),
            [
                Local::File("./patches/a.patch"),
                Local::FromProjectRoot("b.patch")
            ]
        );
        assert_eq!(
            locals("patch:@scope/x@file%3A./vendor/x.tgz#builtin<compat/x>&p.patch"),
            [Local::File("p.patch"), Local::Copied("./vendor/x.tgz")]
        );
        for remote in [
            "^1.2.3",
            "latest",
            "npm:other@1",
            "workspace:*",
            "catalog:",
            "github:user/repo",
            "git+https://example.com/r.git#v1",
            "https://example.com/x.tgz",
            "patch:x@npm%3A1#builtin<compat/x>",
        ] {
            assert_eq!(locals(remote), [], "{remote}");
        }
    }
}
