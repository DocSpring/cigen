//! Package runners, which fetch a package from a registry and run it (#715): `npx`, `npm exec`,
//! `pnpm dlx`, `yarn dlx`, `bunx`, `uvx` and `pipx run`. Without an exact version the registry
//! serves whatever is current, which no file the job hashes holds, so the same hash may run
//! different code.
//!
//! A package with an exact version (`prettier@3.3.3`, `ruff==0.6.9`) is hashed with the step's
//! text. `npx`, `npm exec` and `bunx` run a package the project installed without fetching it,
//! so one the project declares is hashed with its lockfile: the step walk checks that
//! (`Carried::packages`). The others fetch whatever the project holds, so they need the version.

/// A package a runner may fetch without an exact version.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::inputs::paths::strict) enum Fetch {
    /// It runs the project's copy of this package when one is installed, and fetches it
    /// otherwise (`npx eslint`).
    Local(String),
    /// It fetches this package at whatever version is current (`pnpm dlx create-vite`).
    Current(String),
}

/// Node's runners that use an installed package first.
const LOCAL_FIRST: &[&str] = &["npx", "bunx"];

/// What `program` with the words `texts` may fetch, or `None` when it runs no package runner
/// or fetches only exact versions.
pub(in crate::inputs::paths::strict) fn fetches(program: &str, texts: &[&str]) -> Option<Fetch> {
    let after = |at: usize| &texts[at + 1..];
    let first = texts.iter().position(|text| !text.starts_with('-'));
    let subcommand = first.map(|at| (texts[at], at));
    match (program, subcommand) {
        (local, _) if LOCAL_FIRST.contains(&local) => node(texts, true),
        ("pnpx", _) => node(texts, false),
        ("npm", Some(("exec" | "x", at))) => node(after(at), true),
        ("bun", Some(("x", at))) => node(after(at), true),
        ("pnpm" | "yarn", Some(("dlx", at))) => node(after(at), false),
        ("uvx", _) => python(texts),
        ("uv", Some(("tool", at))) if after(at).first() == Some(&"run") => python(&after(at)[1..]),
        ("pipx", Some(("run", at))) => python(after(at)),
        _ => None,
    }
}

/// The package a node runner's words fetch: `--package`'s values, or else the first word that
/// isn't an option. `--no` (npm's `--no-install`) fetches nothing.
fn node(texts: &[&str], local_first: bool) -> Option<Fetch> {
    if texts
        .iter()
        .any(|text| matches!(*text, "--no" | "--no-install" | "--offline"))
    {
        return None;
    }
    let mut packages = Vec::new();
    let mut words = texts.iter();
    let mut program = None;
    while let Some(text) = words.next() {
        if let Some(value) = text.strip_prefix("--package=") {
            packages.push(value.to_string());
        } else if matches!(*text, "--package" | "-p") {
            packages.extend(words.next().map(|value| value.to_string()));
        } else if *text == "--" || !text.starts_with('-') {
            program = if *text == "--" {
                words.next()
            } else {
                Some(text)
            };
            break;
        }
    }
    if packages.is_empty() {
        packages.extend(program.map(|text| text.to_string()));
    }
    let unpinned = packages.into_iter().find(|package| !node_pinned(package))?;
    Some(match local_first {
        true => Fetch::Local(name(&unpinned).to_string()),
        false => Fetch::Current(unpinned),
    })
}

/// The packages a Python runner's words fetch: `--from`'s and `--with`'s values (pipx's
/// `--spec`), and the first word that isn't an option unless `--from` named the package.
fn python(texts: &[&str]) -> Option<Fetch> {
    let mut packages = Vec::new();
    let mut from = false;
    let mut words = texts.iter();
    while let Some(text) = words.next() {
        let valued = ["--from", "--with", "--spec", "-w"];
        if let Some((option, value)) = text.split_once('=').filter(|(o, _)| valued.contains(o)) {
            from |= option != "--with" && option != "-w";
            packages.push(value.to_string());
        } else if valued.contains(text) {
            from |= !matches!(*text, "--with" | "-w");
            packages.extend(words.next().map(|value| value.to_string()));
        } else if !text.starts_with('-') {
            if !from {
                packages.push(text.to_string());
            }
            break;
        }
    }
    let unpinned = packages
        .into_iter()
        .find(|package| !python_pinned(package))?;
    Some(Fetch::Current(unpinned))
}

/// A package's name without its version (`@scope/name@1` is `@scope/name`).
pub(in crate::inputs) fn name(package: &str) -> &str {
    match package.rfind('@') {
        Some(at) if at > 0 => &package[..at],
        _ => package,
    }
}

/// Whether a node package spec names one exact version (`x@1.2.3`, `@s/x@1.2.3-rc.1`), or is a
/// path in the project (`./tools/gen`), which fetches nothing.
fn node_pinned(package: &str) -> bool {
    if package.starts_with("./") || package.starts_with("../") {
        return true;
    }
    match package.rfind('@') {
        Some(at) if at > 0 => exact(&package[at + 1..]),
        _ => false,
    }
}

/// Whether a Python requirement names one exact version (`ruff==0.6.9`, uv's `ruff@0.6.9`).
fn python_pinned(package: &str) -> bool {
    let version = package
        .split_once("==")
        .map(|(_, version)| version)
        .or_else(|| package.rsplit_once('@').map(|(_, version)| version));
    version.is_some_and(|version| {
        !version.starts_with('=')
            && version.split('.').all(|part| !part.is_empty())
            && version.chars().next().is_some_and(|c| c.is_ascii_digit())
            && version
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.')
    })
}

/// Whether `version` is a whole semantic version: three numbers, then an optional pre-release
/// or build (`1.2.3`, `1.2.3-rc.1+b5`), not a range or a tag (`^1`, `1.x`, `latest`).
fn exact(version: &str) -> bool {
    let core = version.split(['-', '+']).next().unwrap_or_default();
    let parts: Vec<&str> = core.split('.').collect();
    let rest = &version[core.len()..];
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
        && rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fetched(command: &str) -> Option<Fetch> {
        let words: Vec<&str> = command.split_whitespace().collect();
        fetches(words[0], &words[1..])
    }

    #[test]
    fn a_runner_fetches_what_it_has_no_exact_version_of() {
        let local = |name: &str| Some(Fetch::Local(name.to_string()));
        let current = |spec: &str| Some(Fetch::Current(spec.to_string()));
        for (command, fetch) in [
            ("npx eslint .", local("eslint")),
            ("npx -y create-vite@latest app", local("create-vite")),
            ("npx --package=@s/x@^1 run", local("@s/x")),
            ("npx -p typescript tsc", local("typescript")),
            ("npm exec -- prettier --check .", local("prettier")),
            ("npm x jest", local("jest")),
            ("bunx vitest", local("vitest")),
            ("bun x vitest", local("vitest")),
            ("pnpm dlx create-vite", current("create-vite")),
            ("pnpm dlx npm@10", current("npm@10")),
            ("yarn dlx -p @s/x@1.x run", current("@s/x@1.x")),
            ("pnpx cowsay", current("cowsay")),
            ("uvx ruff check", current("ruff")),
            ("uvx --from ruff ruff check", current("ruff")),
            ("uvx --with requests>=2 x==1.0", current("requests>=2")),
            ("uvx --with requests==2.32.3 x==1.0", None),
            ("uv tool run black", current("black")),
            ("pipx run --spec black>=24 black", current("black>=24")),
            ("npx eslint@9.1.0 .", None),
            ("npx --no eslint .", None),
            ("npx --no-install eslint .", None),
            ("npx ./tools/gen", None),
            ("pnpm dlx create-vite@5.5.2", None),
            ("uvx ruff@0.6.9 check", None),
            ("uvx --from ruff==0.6.9 ruff", None),
            ("pipx run black==24.8.0", None),
            ("pnpm exec eslint", None),
            ("npm run test", None),
            ("yarn eslint", None),
        ] {
            assert_eq!(fetched(command), fetch, "{command}");
        }
    }

    #[test]
    fn only_a_whole_version_is_exact() {
        for (version, whole) in [
            ("1.2.3", true),
            ("1.2.3-rc.1+b5", true),
            ("10.20.30", true),
            ("1.2", false),
            ("^1.2.3", false),
            ("1.x.3", false),
            ("latest", false),
            ("1.2.3 || 2", false),
        ] {
            assert_eq!(exact(version), whole, "{version}");
        }
    }
}
