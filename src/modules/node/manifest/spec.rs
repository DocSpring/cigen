//! Dependency specs, and what each points at in the project.

/// What a dependency spec points at in the project, if anything.
#[derive(Debug, PartialEq)]
pub(super) enum Local {
    /// Installed from a tarball or a directory (`file:`): pnpm and Yarn copy it, npm links it.
    Copied(String),
    /// Installed as a link to a package directory.
    Linked(String),
    /// A file the install reads: a patch, or a script that builds the package.
    File(String),
    /// Yarn's `~/` patch path: relative to the project's root, wherever Yarn finds it.
    FromProjectRoot(String),
}

/// What `spec` points at in the project: none, one, or several (a `patch:` with its patches and
/// what the patched descriptor points at). Fails, saying why, for a form cigen can't read.
pub(super) fn locals(spec: &str) -> Result<Vec<Local>, String> {
    let spec = spec.trim();
    if let Some(rest) = spec.strip_prefix("patch:") {
        return patch_locals(rest);
    }
    // Yarn binds a descriptor to its parent with `::locator=...`, which isn't part of the path.
    let path = |rest: &str| {
        rest.split_once("::")
            .map_or(rest, |(path, _)| path)
            .to_string()
    };
    let local = if let Some(rest) = spec.strip_prefix("file:") {
        // Yarn's resolved form repeats the path after a `#` (`file:./x.tgz#./x.tgz`).
        let rest = rest.split_once('#').map_or(rest, |(path, _)| path);
        Local::Copied(path(rest))
    } else if let Some(rest) = spec
        .strip_prefix("link:")
        .or_else(|| spec.strip_prefix("portal:"))
    {
        Local::Linked(path(rest))
    } else if let Some(rest) = spec.strip_prefix("exec:") {
        Local::File(path(rest))
    } else if is_bare_path(spec) {
        // npm reads a bare path as `file:`. `/`, `~/` and a drive are outside the project:
        // `resolve` says so.
        Local::Copied(spec.to_string())
    } else {
        return Ok(Vec::new());
    };
    Ok(vec![local])
}

/// Whether npm reads `spec` as a path: npm-package-arg's `/^(?:[.]|~[/]|[/]|[a-zA-Z]:)/`. Any
/// spec starting with `.` (`.`, `./lib`, `.lib/x`), `~/` (only: `~1.2.3` is a tilde range), `/`,
/// or a drive letter and `:` (`C:/x`).
fn is_bare_path(spec: &str) -> bool {
    let bytes = spec.as_bytes();
    spec.starts_with(['.', '/'])
        || spec.starts_with("~/")
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
}

/// `patch:<source>#<patch>&<patch>::<params>`, where Yarn percent-encodes the source and each
/// patch (`%` as `%25`, `:` as `%3A`, `#` as `%23`): the patches, and what the source points at,
/// read again, so a patch of a patch or of a `file:` tarball is followed.
fn patch_locals(rest: &str) -> Result<Vec<Local>, String> {
    let body = rest.split_once("::").map_or(rest, |(body, _)| body);
    let Some((source, patches)) = body.split_once('#') else {
        return Err("a `patch:` with no `#` and patch file".to_string());
    };
    let mut found = Vec::new();
    for patch in patches.split('&').filter(|patch| !patch.is_empty()) {
        let patch = decode(patch)?;
        if patch.starts_with("builtin<") {
            continue;
        }
        found.push(match patch.strip_prefix("~/") {
            Some(path) => Local::FromProjectRoot(path.to_string()),
            None => Local::File(patch),
        });
    }
    let source = decode(source)?;
    // `name@range`, where the name may be scoped (`@scope/name`).
    let unscoped = source.strip_prefix('@').unwrap_or(&source);
    let Some((_, range)) = unscoped.split_once('@') else {
        return Err(format!("its source `{source}` names no range"));
    };
    found.extend(locals(range)?);
    Ok(found)
}

/// `text` with each `%XX` decoded, as Yarn's `decodeURIComponent` does.
fn decode(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text
                .get(i + 1..i + 3)
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                .ok_or_else(|| format!("`{text}` has a `%` that isn't `%XX`"))?;
            out.push(hex);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| format!("`{text}` doesn't decode to UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(spec: &str) -> Vec<Local> {
        locals(spec).unwrap()
    }

    fn copied(path: &str) -> Local {
        Local::Copied(path.to_string())
    }

    fn file(path: &str) -> Local {
        Local::File(path.to_string())
    }

    #[test]
    fn specs_name_what_they_point_at() {
        assert_eq!(found("file:../lib"), [copied("../lib")]);
        assert_eq!(found("./vendor/x.tgz"), [copied("./vendor/x.tgz")]);
        assert_eq!(
            found("link:packages/a"),
            [Local::Linked("packages/a".to_string())]
        );
        assert_eq!(found("portal:../b"), [Local::Linked("../b".to_string())]);
        assert_eq!(found("exec:./gen.js"), [file("./gen.js")]);
        assert_eq!(
            found("file:./x.tgz::locator=app%40workspace%3A."),
            [copied("./x.tgz")]
        );
        for remote in [
            "^1.2.3",
            "latest",
            "npm:other@1",
            "workspace:*",
            "catalog:",
            "github:user/repo",
            "git+https://example.com/r.git#v1",
            "git+file:///srv/repo.git",
            "https://example.com/x.tgz",
            "patch:x@npm%3A1#builtin<compat/x>",
        ] {
            assert_eq!(found(remote), [], "{remote}");
        }
    }

    #[test]
    fn yarn_patches_are_percent_decoded_and_followed() {
        assert_eq!(
            found(
                "patch:lodash@npm%3A4.17.21#./patches/a.patch&~/b.patch::version=4.17.21&hash=abc"
            ),
            [
                file("./patches/a.patch"),
                Local::FromProjectRoot("b.patch".to_string())
            ]
        );
        // A patch path with an encoded `:`.
        assert_eq!(
            found("patch:x@npm%3A1.0.0#./p/a%3Ab.patch"),
            [file("./p/a:b.patch")]
        );
        // A resolved `file:` source, `<path>#<path>`: its tarball once.
        assert_eq!(
            found(
                "patch:x@file%3A./vendor/x.tgz%23./vendor/x.tgz%3A%3Alocator=app%2540workspace%253A.#./p/x.patch"
            ),
            [file("./p/x.patch"), copied("./vendor/x.tgz")]
        );
        // A bound `file:` source: its tarball, without the locator.
        assert_eq!(
            found("patch:x@file%3A./vendor/x.tgz%3A%3Alocator=app%2540workspace%253A.#./p/x.patch"),
            [file("./p/x.patch"), copied("./vendor/x.tgz")]
        );
        // A patch of a patch: both patches.
        assert_eq!(
            found(
                "patch:x@patch%3Ax@npm%253A1.0.0%23./p/inner.patch%3A%3Aversion=1.0.0#./p/outer.patch"
            ),
            [file("./p/outer.patch"), file("./p/inner.patch")]
        );
        assert_eq!(
            found("patch:@scope/x@file%3A./vendor/x.tgz#builtin<compat/x>&p.patch"),
            [file("p.patch"), copied("./vendor/x.tgz")]
        );
    }

    #[test]
    fn a_form_cigen_cant_read_says_why() {
        for spec in [
            "patch:x@npm%3A1.0.0",
            "patch:x@1#./p/%zz.patch",
            "patch:noversion#./p.patch",
        ] {
            assert!(locals(spec).is_err(), "{spec}");
        }
    }
}
