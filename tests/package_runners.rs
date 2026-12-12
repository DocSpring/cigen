//! #715: package runners fetch a package from the registry at whatever version is current, which
//! no file the job hashes holds. A job whose step runs one always runs, unless the package has an
//! exact version, or (for `npx`, `npm exec` and `bunx`, which run an installed copy first) a
//! `package.json` where the step runs declares it and an earlier install put it in
//! `node_modules`, so the lockfile the job hashes holds it.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::{always_runs_warning, fixture_in, job_hash};

/// A job's commands, with the files the project holds.
type Case<'a> = (&'a [&'a str], &'a [(&'a str, &'a str)]);

/// A command, the files the project holds, and whether it reads.
type BinCase<'a> = (&'a str, &'a [(&'a str, &'a str)], bool);

const REFUSED: &str = "a package runner fetching a package";

/// The job's steps, one per command. `in <dir>: <command>` gives the step a
/// `working-directory`.
fn steps(commands: &[&str]) -> String {
    (commands.iter())
        .map(|command| match command.split_once(": ") {
            Some((dir, command)) if dir.starts_with("in ") => format!(
                "          - working-directory: {}\n            run: |\n              {command}\n",
                &dir[3..]
            ),
            _ => format!("          - run: |\n              {command}\n"),
        })
        .collect()
}

/// The always-runs line for a job running `commands`, with `files` in the project.
fn warning(commands: &[&str], files: &[(&str, &str)]) -> Option<String> {
    let repo: FixtureRepo = fixture_in("", "", "", &steps(commands), "tools/check.sh");
    for (path, text) in files {
        repo.write(path, text);
    }
    always_runs_warning(&repo)
}

fn refused(commands: &[&str], files: &[(&str, &str)]) -> bool {
    warning(commands, files)
        .as_deref()
        .is_some_and(|line| line.contains(REFUSED))
}

fn declaring(package: &str) -> String {
    format!("{{\"name\": \"app\", \"devDependencies\": {{\"{package}\": \"^9.0.0\"}}}}\n")
}

#[test]
fn a_runner_fetching_the_current_version_makes_the_job_run() {
    let eslint = declaring("eslint");
    let root = [("package.json", eslint.as_str())];
    let web = [("web/package.json", eslint.as_str())];
    let other = [("other/package.json", eslint.as_str())];
    let cases: &[Case] = &[
        (&["npx eslint ."], &[]),
        (&["npx eslint ."], &other),
        (&["npm ci && cd web && npx eslint ."], &other),
        // Declared, but never installed: npx fetches the newest release (#725's review).
        (&["npx eslint ."], &root),
        (&["npx eslint . && npm ci"], &root),
        // Installed where the package isn't declared, outside a workspace.
        (&["npm ci && cd web && npx eslint ."], &web),
        (&["npm ci", "cd web && npx eslint ."], &web),
        // An install that doesn't come from the lockfile (#725's review).
        (&["npm install eslint && npx eslint ."], &root),
        (&["npm install eslint@latest && npx eslint ."], &root),
        (&["npm i -g eslint && npx eslint ."], &root),
        (&["npm install --no-package-lock && npx eslint ."], &root),
        // A range or a tag the installed copy may not satisfy.
        (&["npm ci && npx eslint@^9 ."], &root),
        (&["npm ci && npx eslint@latest ."], &root),
        (&["npx -y create-vite@latest app"], &[]),
        (&["npm exec -- prettier --check ."], &[]),
        (&["bunx vitest"], &[]),
        (&["env CI=1 npx eslint ."], &[]),
        (&["sh -c 'npx eslint .'"], &[]),
        // `pnpm dlx` and the others fetch even what the project declares.
        (&["npm ci && pnpm dlx eslint ."], &root),
        (&["yarn dlx create-vite app"], &[]),
        (&["pnpx cowsay hi"], &[]),
        (&["uvx ruff check"], &[]),
        (&["uv tool run black --check ."], &[]),
        (&["pipx run black --check ."], &[]),
        (&["uv run --with ruff ruff check ."], &[]),
    ];
    for (commands, files) in cases {
        assert!(refused(commands, files), "{commands:?} {files:?}");
    }
}

#[test]
fn a_pinned_or_installed_package_is_read() {
    let eslint = declaring("eslint");
    let typescript = declaring("typescript");
    let generator = declaring("@s/gen");
    let lock = "{\"lockfileVersion\": 3, \"packages\": {\"node_modules/@s/gen\": \
                {\"version\": \"1.0.0\", \"bin\": {\"gen-docs\": \"bin/gen.js\"}}}}\n";
    let workspace = "{\"name\": \"root\", \"workspaces\": [\"web\"]}\n";
    let packages = "{\"name\": \"root\", \"workspaces\": [\"packages/web\"]}\n";
    let eslint_lock = "{\"lockfileVersion\": 3, \"packages\": {\"node_modules/eslint\": \
                       {\"version\": \"9.1.0\", \"bin\": {\"eslint\": \"bin/eslint.js\"}}}}\n";
    let root = [("package.json", eslint.as_str())];
    let web = [("web/package.json", eslint.as_str())];
    let cases: &[Case] = &[
        (&["npm ci && npx eslint ."], &root),
        (&["npm ci", "npx eslint ."], &root),
        (&["yarn && npx eslint ."], &root),
        (&["cd web && npm ci && npx eslint ."], &web),
        (&["in web: npm ci && npx eslint ."], &web),
        (&["cd web && npm ci", "in web: npx eslint ."], &web),
        (&["cd web && npm ci", "cd web/app && npx eslint ."], &web),
        // A workspace root's install fills its packages' `node_modules`.
        (
            &["npm ci", "cd web && npx eslint ."],
            &[
                ("package.json", workspace),
                ("web/package.json", eslint.as_str()),
            ],
        ),
        // A workspace root that declares nothing itself: its lockfile lists the bin, or the
        // workspace `--workspace` names declares it (#725's review).
        (
            &["npm ci && npx eslint ."],
            &[
                ("package.json", packages),
                ("package-lock.json", eslint_lock),
            ],
        ),
        (
            &["npm ci && npm exec --workspace packages/web -- eslint ."],
            &[
                ("package.json", packages),
                ("package-lock.json", eslint_lock),
            ],
        ),
        (
            &["npm ci && npm exec --workspace packages/web -- eslint ."],
            &[
                ("package.json", packages),
                ("packages/web/package.json", eslint.as_str()),
            ],
        ),
        // An install with options that take values (#725's review).
        (
            &["yarn --frozen-lockfile --network-timeout 600000 && npx eslint ."],
            &root,
        ),
        (&["npm ci --loglevel error && npx eslint ."], &root),
        (
            &["npm ci && npx tsc --noEmit"],
            &[("package.json", typescript.as_str())],
        ),
        (
            &["npm ci && npx gen-docs"],
            &[
                ("package.json", generator.as_str()),
                ("package-lock.json", lock),
            ],
        ),
        (&["npm ci && npm exec --workspace web -- eslint ."], &root),
        (&["npx -c 'eslint .'"], &[]),
        (&["npx prettier@3.3.3 --check ."], &[]),
        (&["npx --no prettier --check ."], &[]),
        (&["pnpm dlx create-vite@5.5.2 app"], &[]),
        (&["uvx ruff@0.6.9 check"], &[]),
        (&["uvx --python 3.12 ruff==0.6.9 check"], &[]),
        (&["pipx run black==24.8.0 --check ."], &[]),
        (
            &["pipx run --python python3.12 black==24.8.0 --check ."],
            &[],
        ),
        (&["uv run --with ruff==0.6.9 ruff check ."], &[]),
        (&["pnpm exec eslint ."], &[]),
    ];
    for (commands, files) in cases {
        assert!(
            !refused(commands, files),
            "{commands:?} {files:?}: {:?}",
            warning(commands, files)
        );
    }
}

/// A bin named apart from its package, in pnpm, Yarn and Bun projects (#725's review).
#[test]
fn a_bin_named_apart_from_its_package_is_found() {
    let pnpm_lock = "lockfileVersion: '9.0'\n\npackages:\n\n  '@biomejs/biome@1.8.3':\n    \
                     resolution: {integrity: sha512-x}\n    hasBin: true\n\n  \
                     firebase-tools@13.0.0:\n    resolution: {integrity: sha512-y}\n    \
                     hasBin: true\n\n  '@s/quiet@1.0.0':\n    resolution: {integrity: sha512-z}\n";
    let berry_lock = "__metadata:\n  version: 8\n\n\"@s/gen@npm:^1.0.0\":\n  version: 1.0.0\n  \
                      bin:\n    gen-docs: bin/gen.js\n  languageName: node\n";
    let bun_lock = "{\n  \"lockfileVersion\": 1,\n  \"packages\": {\n    \"@s/gen\": \
                    [\"@s/gen@1.0.0\", \"\", { \"bin\": { \"gen-docs\": \"bin/gen.js\" } }, \
                    \"sha512-x\"],\n  }\n}\n";
    let deps = |names: &[&str]| {
        let list: Vec<String> = (names.iter())
            .map(|name| format!("\"{name}\": \"^1.0.0\""))
            .collect();
        format!("{{\"devDependencies\": {{{}}}}}\n", list.join(", "))
    };
    let pnpm = deps(&["@biomejs/biome", "firebase-tools", "@lhci/cli", "@s/quiet"]);
    let yarn = deps(&["@commitlint/cli", "@s/gen"]);
    let pnpm_files = [
        ("package.json", pnpm.as_str()),
        ("pnpm-lock.yaml", pnpm_lock),
    ];
    let cases: &[BinCase] = &[
        (
            "pnpm install --frozen-lockfile && npx biome ci .",
            &pnpm_files,
            true,
        ),
        ("pnpm install && npx firebase deploy", &pnpm_files, true),
        // pnpm says which packages have bins: one it doesn't mark isn't taken for the bin.
        ("pnpm install && npx quiet", &pnpm_files, false),
        (
            "npm ci && npx lhci autorun",
            &[("package.json", pnpm.as_str())],
            true,
        ),
        (
            "yarn install --frozen-lockfile && npx commitlint --last",
            &[("package.json", yarn.as_str())],
            true,
        ),
        (
            "yarn install --immutable && npx gen-docs",
            &[("package.json", yarn.as_str()), ("yarn.lock", berry_lock)],
            true,
        ),
        (
            "bun install && bunx gen-docs",
            &[("package.json", yarn.as_str()), ("bun.lock", bun_lock)],
            true,
        ),
        (
            "yarn install && npx gen-docs",
            &[("package.json", yarn.as_str())],
            false,
        ),
        // Naming the package reads it.
        (
            "yarn install && npx -p @s/gen gen-docs",
            &[("package.json", yarn.as_str())],
            true,
        ),
    ];
    for (command, files, read) in cases {
        assert_eq!(!refused(&[command], files), *read, "{command} {files:?}");
    }
}

/// The lockfiles that fix an installed package are hashed, the root's and a subdirectory's:
/// changing the version one holds moves the hash.
#[test]
fn the_lockfile_of_an_installed_package_is_hashed() {
    let package = declaring("eslint");
    let lock = |version: &str| {
        format!(
            "{{\"lockfileVersion\": 3, \"packages\": {{\"node_modules/eslint\": \
             {{\"version\": \"{version}\"}}}}}}\n"
        )
    };
    for (step, dir) in [
        ("run: npm ci && npx eslint .", ""),
        ("run: cd web && npm ci && npx eslint .", "web/"),
        (
            "working-directory: web\n            run: npm ci && npx eslint .",
            "web/",
        ),
    ] {
        let config = format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
             image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          - {step}\n"
        );
        let package_path = format!("{dir}package.json");
        let lock_path = format!("{dir}package-lock.json");
        let hash = |version: &str| {
            let lock = lock(version);
            job_hash(&[
                (".cigen/config.yml", config.as_str()),
                ("src/lib.rs", "pub fn one() {}\n"),
                (package_path.as_str(), package.as_str()),
                (lock_path.as_str(), lock.as_str()),
            ])
        };
        assert_ne!(hash("9.1.0"), hash("9.2.0"), "{step}");
    }
}

/// The node module's install counts: with it a later `npx` of a declared package reads, and
/// without it the same step makes the job always run.
#[test]
fn the_node_modules_install_counts() {
    let eslint = declaring("eslint");
    for (module, read) in [("modules:\n  - node: { path: web }\n", true), ("", false)] {
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", "provider: github\n")
            .write(
                ".cigen/workflows/ci/jobs/test.yml",
                &format!(
                    "image: ubuntu-latest\n{module}inputs: \"src/**\"\nsteps:\n  - run: cd web && npx eslint .\n"
                ),
            )
            .write("web/package.json", &eslint)
            .write("web/package-lock.json", "{\"lockfileVersion\": 3, \"packages\": {}}\n")
            .write("web/.node-version", "22.11.0\n")
            .write("src/index.js", "export const one = 1;\n");
        repo.commit("initial");
        let warning = always_runs_warning(&repo);
        let refused = warning
            .as_deref()
            .is_some_and(|line| line.contains(REFUSED));
        assert_eq!(!refused, read, "{module}: {warning:?}");
    }
}
