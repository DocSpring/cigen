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

/// What a script does with node packages, in order: the step walk takes a package a runner
/// finds installed as the lockfile's only after an install (#725's review).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    /// An install from the lockfile, where the script is (`npm ci`, `pnpm install`): `moved`
    /// when a move came before it, so it may not be where the step starts.
    Install { moved: bool },
    /// A package a runner runs from the installed tree, or fetches when it isn't there, with the
    /// workspace it runs in (`npm exec --workspace packages/web`), if one is named.
    Run {
        bin: String,
        workspace: Option<String>,
    },
}

/// Node's runners that use an installed package first.
const LOCAL_FIRST: &[&str] = &["npx", "bunx"];

/// Whether `program` with the words `texts` installs a project's node packages: `npm ci` or
/// `install`, `pnpm install`, `yarn` alone or `yarn install`, and `bun install`.
///
/// Only an install from the lockfile counts: one that names a package (`npm install eslint`),
/// installs globally (`-g`) or leaves the lockfile out (`--no-package-lock`) may put any version
/// in place (#725's review). Only `npm install`, `pnpm install` and `bun install` take package
/// names: a word there that isn't the value of an option known to take one is a package. An
/// option not known is taken to have no value. `npm ci` and Yarn 1's `yarn install` take none,
/// so a word after them is an option's value.
pub(in crate::inputs) fn installs(program: &str, texts: &[&str]) -> bool {
    let mut words = texts.iter();
    let mut subcommand = None;
    let mut names_more = false;
    while let Some(text) = words.next() {
        if matches!(
            *text,
            "-g" | "--global" | "--no-package-lock" | "--no-lockfile"
        ) {
            return false;
        }
        if INSTALL_VALUED.contains(text) {
            words.next();
        } else if !text.starts_with('-') && !text.bytes().all(|byte| byte.is_ascii_digit()) {
            match subcommand {
                None => subcommand = Some(*text),
                Some(_) => names_more = true,
            }
        }
    }
    match (program, subcommand) {
        ("npm", Some("ci" | "clean-install")) | ("yarn", None | Some("install")) => true,
        ("npm" | "pnpm" | "bun", Some("install" | "i")) => !names_more,
        _ => false,
    }
}

/// Options of an install that take the next word as their value.
const INSTALL_VALUED: &[&str] = &[
    "--prefix",
    "--workspace",
    "-w",
    "--filter",
    "-F",
    "--cache",
    "--registry",
    "--cwd",
    "-C",
    // npm
    "--loglevel",
    "--omit",
    "--include",
    "--install-strategy",
    "--audit-level",
    // Yarn 1
    "--network-timeout",
    "--network-concurrency",
    "--mutex",
    "--cache-folder",
    "--modules-folder",
    // pnpm
    "--reporter",
    "--store-dir",
    "--virtual-store-dir",
];

/// The workspace `npm exec` or `npx` runs in: `--workspace`'s or `-w`'s value.
pub(in crate::inputs) fn workspace(texts: &[&str]) -> Option<String> {
    let mut words = texts.iter();
    while let Some(text) = words.next() {
        if let Some(value) = text.strip_prefix("--workspace=") {
            return Some(value.to_string());
        }
        if matches!(*text, "--workspace" | "-w") {
            return words.next().map(|value| value.to_string());
        }
        if *text == "--" {
            break;
        }
    }
    None
}

/// The options of node's runners that take a value, which is never the package.
const NODE_VALUED: &[&str] = &[
    "--workspace",
    "-w",
    "--prefix",
    "--registry",
    "--userconfig",
    "--cache",
    "--call",
    "-c",
];

/// The options of Python's runners that take a value, which is never the package.
const PYTHON_VALUED: &[&str] = &[
    "--python",
    "-p",
    "--index-url",
    "--extra-index-url",
    "--default-index",
    "--index",
    "--exclude-newer",
    "--constraints",
    "-c",
    "--pip-args",
];

/// Whether `text` is one of `valued` with its value in the next word (`--prefix web`), not
/// after `=`.
fn takes_next(text: &str, valued: &[&str]) -> bool {
    valued.contains(&text)
}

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
        // `uv run` runs the project's environment, plus each `--with` from the registry.
        ("uv", Some(("run", at))) => with_only(after(at)),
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
    // `-c` runs its text with the installed bins on `PATH`, and fetches only `--package`'s.
    let mut call = false;
    while let Some(text) = words.next() {
        if let Some(value) = text.strip_prefix("--package=") {
            packages.push(value.to_string());
        } else if matches!(*text, "--package" | "-p") {
            packages.extend(words.next().map(|value| value.to_string()));
        } else if takes_next(text, NODE_VALUED) {
            call |= matches!(*text, "-c" | "--call");
            words.next();
        } else if text.starts_with("--call=") {
            call = true;
        } else if *text == "--" || !text.starts_with('-') {
            if call {
                break;
            }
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
    // A range or a tag (`eslint@^9`, `eslint@latest`) is fetched when the installed copy
    // doesn't satisfy it, and nothing hashed holds what it fetches.
    Some(match local_first && name(&unpinned) == unpinned {
        true => Fetch::Local(unpinned),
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
        } else if takes_next(text, PYTHON_VALUED) {
            words.next();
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

/// What `uv run`'s words fetch: each `--with`, which resolves from the registry rather than
/// `uv.lock`, and any `--with-requirements` file, whose lines cigen doesn't read.
fn with_only(texts: &[&str]) -> Option<Fetch> {
    let mut words = texts.iter();
    while let Some(text) = words.next() {
        let value = match text.split_once('=') {
            Some(("--with", value)) => Some(value.to_string()),
            _ if *text == "--with" => words.next().map(|value| value.to_string()),
            _ if text.starts_with("--with-requirements") => {
                return Some(Fetch::Current(text.to_string()));
            }
            _ if *text == "--" || !text.starts_with('-') => break,
            _ => None,
        };
        if let Some(value) = value
            && !python_pinned(&value)
        {
            return Some(Fetch::Current(value));
        }
    }
    None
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
            // A range or a tag fetches unless the installed copy satisfies it (#725's review).
            (
                "npx -y create-vite@latest app",
                current("create-vite@latest"),
            ),
            ("npx --package=@s/x@^1 run", current("@s/x@^1")),
            ("npx eslint@^9 .", current("eslint@^9")),
            // The values of options that take one aren't the package.
            ("npm exec --workspace web -- eslint", local("eslint")),
            ("npx --prefix web eslint", local("eslint")),
            ("npx -c 'eslint .'", None),
            ("npx -p eslint -c 'eslint .'", local("eslint")),
            ("uvx --python 3.12 ruff==0.6.9", None),
            ("uvx --python 3.12 ruff", current("ruff")),
            ("pipx run --python python3.12 black==24.8.0", None),
            ("uv run --with ruff ruff check", current("ruff")),
            ("uv run --with=pytest-cov pytest", current("pytest-cov")),
            ("uv run --with ruff==0.6.9 ruff check", None),
            (
                "uv run --with-requirements extra.txt pytest",
                current("--with-requirements"),
            ),
            ("uv run pytest", None),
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

    #[test]
    fn an_install_from_the_lockfile_is_one() {
        for (command, installs) in [
            ("npm ci", true),
            ("npm install", true),
            ("npm --silent ci", true),
            ("pnpm install --frozen-lockfile", true),
            ("yarn", true),
            ("yarn --frozen-lockfile", true),
            ("yarn install --immutable", true),
            ("bun install", true),
            ("npm run build", false),
            ("yarn build", false),
            ("pnpm exec eslint", false),
            ("npx eslint", false),
            // Not from the lockfile (#725's review).
            ("npm install eslint", false),
            ("npm install eslint@latest", false),
            ("npm i -g eslint", false),
            ("npm install --no-package-lock", false),
            ("pnpm install --no-lockfile", false),
            ("yarn add eslint", false),
            ("npm ci --prefix web", true),
            // Options with values, known or not (#725's review).
            ("npm ci --loglevel error", true),
            ("npm ci --omit dev", true),
            ("npm ci --some-new-option value", true),
            ("npm install --omit dev", true),
            ("npm install --loglevel error", true),
            ("npm install --audit-level high", true),
            // A number is an option's value, known or not.
            ("pnpm install --child-concurrency 4", true),
            ("yarn --some-timeout 600000", true),
            ("yarn --frozen-lockfile --network-timeout 600000", true),
            ("yarn install --frozen-lockfile --mutex network", true),
            ("pnpm install --reporter append-only", true),
            (
                "pnpm install --frozen-lockfile --store-dir .pnpm-store",
                true,
            ),
            ("pnpm install --filter web", true),
        ] {
            let words: Vec<&str> = command.split_whitespace().collect();
            assert_eq!(
                super::installs(words[0], &words[1..]),
                installs,
                "{command}"
            );
        }
    }
}
