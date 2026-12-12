//! #715: package runners fetch a package from the registry at whatever version is current, which
//! no file the job hashes holds. A job whose step runs one always runs, unless the package has an
//! exact version, or (for `npx`, `npm exec` and `bunx`, which run an installed copy first) a
//! `package.json` where the step runs declares it, so the lockfile the job hashes holds it.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::{always_runs_warning, block_step, fixture_in, job_hash};

const REFUSED: &str = "a package runner fetching a package";

/// The always-runs line for a job running `step`, with `files` in the project.
fn warning(step: &str, files: &[(&str, &str)]) -> Option<String> {
    let repo: FixtureRepo = fixture_in("", "", "", &block_step(step), "tools/check.sh");
    for (path, text) in files {
        repo.write(path, text);
    }
    always_runs_warning(&repo)
}

fn declaring(package: &str) -> String {
    format!("{{\"name\": \"app\", \"devDependencies\": {{\"{package}\": \"^9.0.0\"}}}}\n")
}

#[test]
fn a_runner_fetching_the_current_version_makes_the_job_run() {
    let eslint = declaring("eslint");
    for (step, files) in [
        ("npx eslint .", &[][..]),
        (
            "npx eslint .",
            &[("other/package.json", eslint.as_str())][..],
        ),
        (
            "cd web && npx eslint .",
            &[("other/package.json", eslint.as_str())][..],
        ),
        ("npx -y create-vite@latest app", &[][..]),
        ("npm exec -- prettier --check .", &[][..]),
        ("bunx vitest", &[][..]),
        ("env CI=1 npx eslint .", &[][..]),
        ("sh -c 'npx eslint .'", &[][..]),
        // `pnpm dlx` and the others fetch even what the project declares.
        (
            "pnpm dlx eslint .",
            &[("package.json", eslint.as_str())][..],
        ),
        ("yarn dlx create-vite app", &[][..]),
        ("pnpx cowsay hi", &[][..]),
        ("uvx ruff check", &[][..]),
        ("uv tool run black --check .", &[][..]),
        ("pipx run black --check .", &[][..]),
    ] {
        let warning = warning(step, files);
        assert!(
            warning
                .as_deref()
                .is_some_and(|line| line.contains(REFUSED)),
            "{step} {files:?}: {warning:?}"
        );
    }
}

#[test]
fn a_pinned_or_declared_package_is_read() {
    let eslint = declaring("eslint");
    let typescript = declaring("typescript");
    let lock = "{\"lockfileVersion\": 3, \"packages\": {\"node_modules/@s/gen\": \
                {\"version\": \"1.0.0\", \"bin\": {\"gen-docs\": \"bin/gen.js\"}}}}\n";
    for (step, files) in [
        ("npx eslint .", &[("package.json", eslint.as_str())][..]),
        (
            "cd web && npx eslint .",
            &[("web/package.json", eslint.as_str())][..],
        ),
        (
            "cd web && npx eslint .",
            &[("package.json", eslint.as_str())][..],
        ),
        // A directory above the step's declares it.
        (
            "cd web/app && npx eslint .",
            &[("web/package.json", eslint.as_str())][..],
        ),
        (
            "npx tsc --noEmit",
            &[("package.json", typescript.as_str())][..],
        ),
        ("npx gen-docs", &[("package-lock.json", lock)][..]),
        ("npx prettier@3.3.3 --check .", &[][..]),
        ("npx --no prettier --check .", &[][..]),
        ("pnpm dlx create-vite@5.5.2 app", &[][..]),
        ("uvx ruff@0.6.9 check", &[][..]),
        ("pipx run black==24.8.0 --check .", &[][..]),
        ("pnpm exec eslint .", &[][..]),
    ] {
        let warning = warning(step, files);
        assert!(
            !warning
                .as_deref()
                .is_some_and(|line| line.contains(REFUSED)),
            "{step} {files:?}: {warning:?}"
        );
    }
}

/// A declared package is the lockfile's: changing the version it holds moves the hash.
#[test]
fn the_lockfile_of_a_declared_package_is_hashed() {
    let config = "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
                  image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          \
                  - run: npx eslint .\n";
    let package = declaring("eslint");
    let hash = |version: &str| {
        let lock = format!(
            "{{\"lockfileVersion\": 3, \"packages\": {{\"node_modules/eslint\": {{\"version\": \"{version}\"}}}}}}\n"
        );
        job_hash(&[
            (".cigen/config.yml", config),
            ("src/lib.rs", "pub fn one() {}\n"),
            ("package.json", package.as_str()),
            ("package-lock.json", lock.as_str()),
        ])
    };
    assert_ne!(hash("9.1.0"), hash("9.2.0"));
}
