use super::*;

fn verdict(command: &str) -> Verdict {
    let words: Vec<String> = command.split_whitespace().map(str::to_string).collect();
    judge(&words)
}

#[test]
fn commands_that_start_nothing_are_fine() {
    for command in [
        "echo hello",
        "mkdir -p out",
        "cd web",
        "cp a.txt b.txt",
        "curl -fsSL https://example.com/x -o x",
        "tar czf out.tgz dist",
        "grep -c x src/lib.rs",
        "git fetch origin main",
        "git diff --exit-code",
        "git config user.name ci",
        "cargo fmt --check",
        "cargo +nightly fmt",
        "cargo --version",
        "rustup component add clippy",
        "bundle install --jobs 4",
        "bundle config set path vendor",
        "gem install bundler",
        "pip install ruff",
        "python -m pip install ruff",
        "python3 -m venv .venv",
        "python --version",
        "node -v",
        "ruby --version",
        "go mod download",
        "corepack enable",
        "npm ci --ignore-scripts",
        "yarn --version",
        "npm config set x y",
        "bundle exec rubocop",
        "npx eslint .",
        "uv run pytest",
        "composer install --no-scripts",
        "terraform fmt -check",
    ] {
        assert_eq!(verdict(command), Verdict::Fine, "{command}");
    }
}

#[test]
fn a_build_or_test_command_runs_project_code() {
    for (command, family) in [
        ("cargo test --workspace", "rust"),
        ("cargo clippy --all-targets", "rust"),
        ("cargo +nightly build", "rust"),
        ("rspec spec/models", "ruby"),
        ("rubocop", "ruby"),
        ("pytest -q", "python"),
        ("python -m pytest", "python"),
        ("pip install .", "python"),
        ("pip install -r requirements.txt", "python"),
        ("pip install -e .[dev]", "python"),
        ("uv sync", "python"),
        ("poetry install", "python"),
        ("go test ./...", "go"),
        ("eslint .", "node"),
        ("tsc --noEmit", "node"),
        ("bun test", "node"),
    ] {
        assert_eq!(verdict(command), Verdict::RunsProject(family), "{command}");
    }
}

#[test]
fn a_package_manager_runs_a_script_or_an_install() {
    for (command, script) in [
        ("yarn build", "build"),
        ("npm run build", "build"),
        ("npm test", "test"),
        ("npm t", "test"),
        ("pnpm lint", "lint"),
        ("pnpm run lint", "lint"),
        ("bun run build", "build"),
        ("yarn eslint", "eslint"),
    ] {
        assert_eq!(
            verdict(command),
            Verdict::Script(script.to_string()),
            "{command}"
        );
    }
    for command in [
        "yarn",
        "yarn install --immutable",
        "npm ci",
        "pnpm install --frozen-lockfile",
        "npm i",
        "bun install",
        "yarn --immutable",
    ] {
        assert_eq!(verdict(command), Verdict::Install, "{command}");
    }
}

/// Each of these hands control to a program the project chooses, or reads files cigen
/// doesn't name.
#[test]
fn anything_else_may_start_any_tool() {
    for command in [
        "make test",
        "bin/rails test",
        "./gradlew build",
        "rake assets:precompile",
        "ruby bin/rails assets:precompile",
        "ruby -S rake assets:precompile",
        "python -m tox",
        "python tools/x.py",
        "python3 -c pass",
        "node tools/x.js",
        "php artisan test",
        "java -jar x.jar",
        "cargo run --bin x",
        "cargo xtask ci",
        "cargo make ci",
        "go run ./cmd/x",
        "go generate ./...",
        "bundle rake",
        "npm x eslint",
        "npm rebuild",
        "npm version patch",
        "npm --prefix web run build",
        "npm run build --workspaces",
        "pnpm --filter web exec make x",
        "pnpm -r build",
        "yarn workspaces foreach run build",
        "yarn --cwd web build",
        "composer install",
        "uv tool run tox",
        "git submodule foreach make",
        "git rebase --exec make main",
        "git archive HEAD",
        "git -c core.pager=x log",
        "sed -n 1p x",
        "tar xf x.tar --to-command=make",
        "tar czf /tmp/src.tgz .",
        "cp -r . /tmp/ctx",
        "zip -r out.zip .",
        "grep -rn TODO .",
        "grep -rn TODO",
        "cat *.lock",
        "cp $GITHUB_WORKSPACE /tmp/x",
        "cat ../x",
        "terraform plan",
        "xargs make",
        "find . -name x",
        "/usr/local/bin/test x",
    ] {
        assert!(
            matches!(verdict(command), Verdict::Unknown(_)),
            "{command}: {:?}",
            verdict(command)
        );
    }
}

/// Round 2's spellings (#348 review 2): a runner reached through its own option, an option's
/// value read as the program, a wrapper's subcommand that runs a command, a joined pip spelling,
/// an option that starts a program, and a subcommand found past a global option. Each leaves the
/// job alone under the default.
#[test]
fn an_option_the_default_doesnt_know_leaves_the_job_alone() {
    for command in [
        "poetry -n run pytest",
        "poetry --no-interaction run pytest",
        "poetry -C . run pytest",
        "uv --no-cache run pytest",
        "uv --directory . run pytest",
        "uv run --group test pytest",
        "uv run --extra test pytest",
        "uv run --package test pytest",
        "uv run --with jq pytest",
        "bundle --verbose exec rspec",
        "bundle --gemfile=G exec make wasm",
        "pnpm --silent exec tsc --noEmit",
        "npm --silent exec -- vitest run",
        "yarn --silent exec tsc",
        "mise --quiet exec -- cargo test",
        "pipenv --quiet run pytest",
        "rustup run stable cargo test",
        "rustup run stable make wasm",
        "brew bundle exec -- make wasm",
        "pip install -e.",
        "pip install --editable=.",
        "pip install -rrequirements.txt",
        "pip install -c constraints.txt ruff",
        "python -m pip install -e.",
        "bun build ./src/index.ts --outdir dist",
        "tar -xf a.tar --to-com=make",
        "tar -xvI make -f a.tar",
        "tar xIf make a.tar",
        "tar -xf a.tar --use-compress-prog=make",
        "zip -T -TT make out.zip a.txt",
        "sort --compress-program=make a.txt",
        "wget --use-askpass=make https://example.com/x",
        "apt-get -o APT::Update::Pre-Invoke::=make update",
        "cargo --config=alias.fmt=test fmt",
        "go -C mod test ./...",
        "npm run build -- --watch",
        "yarn run build --watch",
        "bun tools/x.ts",
    ] {
        let verdict = verdict(command);
        assert!(
            !matches!(
                verdict,
                Verdict::Fine | Verdict::Script(_) | Verdict::Install
            ),
            "{command}: {verdict:?}"
        );
    }
}

/// The plain spellings still narrow.
#[test]
fn known_options_still_narrow() {
    for command in [
        "tar -xzf a.tar.gz -C /tmp",
        "tar xzf a.tar.gz",
        "tar --extract --file=a.tar --strip-components=1",
        "zip -r out.zip dist",
        "sort -u -k2 a.txt",
        "wget -q -O /tmp/x https://example.com/x",
        "curl -fsSL https://example.com/x -o /tmp/x",
        "apt-get install -y --no-install-recommends libpq-dev",
        "apt-get -qqy update",
        "brew install jq",
        "rustup toolchain install stable --profile minimal",
        "rustup component add clippy",
        "cargo fmt --all --check",
        "cargo +nightly fmt --check",
        "cargo fetch --locked",
        "go mod download -x",
        "gofmt -l .",
        "pip install --upgrade pip",
        "bundle install --jobs 4 --retry 3",
        "npx --yes prettier --version",
        "uv run --frozen ruff --version",
        "npm ci --no-audit",
        "yarn install --frozen-lockfile",
        "terraform fmt -check -recursive",
    ] {
        assert!(
            matches!(verdict(command), Verdict::Fine | Verdict::Install),
            "{command}: {:?}",
            verdict(command)
        );
    }
}
