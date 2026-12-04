# Direction

Decided December 2026. This is where cigen is going. What exists today is in [STATUS.md](STATUS.md); when the two
disagree, STATUS.md describes the code and this file describes the goal.

## What cigen is

An agent-first CI compiler whose main job is **skipping work that already passed, and getting that right**.

- You write one small config in `.cigen/`.
- `cigen generate` writes native provider config (`.github/workflows/*.yml`, later `.circleci/config.yml`), which is
  committed. It stays readable, deterministic and checked for drift in CI.
- In CI, the same released `cigen` binary (installed by a generated step) runs in a cheap planner job:
  it hashes each job's inputs, asks a pass-record store which jobs already passed, and the generated config never starts
  a runner for those.
- Locally, agents get answers in a second without pushing: `cigen plan`, `cigen explain <job>`, `cigen expand <job>`.

Coding agents now write nearly all CI config, and they keep hand-writing "skip jobs whose inputs already passed" (232
public pull requests in 215 repositories between September and December 2026, many signed by Claude Code). Each copy is
a few hundred lines of hashing, cache markers and trust rules, and its bugs are silent: a missed input turns a real
failure into a green check. cigen should be the shared, tested implementation.

"Write once, run on any provider" is no longer the headline. Agents translate YAML between providers in minutes, and
GitHub Actions YAML runs on Blacksmith, Depot, Namespace, Forgejo and (in preview) CircleCI. Multiple providers remain a
useful escape hatch.

## Principles

1. **Inputs you can't forget.** A job declares its source files. cigen adds the rest itself: toolchain pins
   (`rust-toolchain.toml`, `.ruby-version`, `.tool-versions`, `packageManager`), lockfiles, image digests, and the job's
   own definition plus every script it calls (job fingerprints).
2. **Skipped jobs never start.** One planner job computes every hash with one batch lookup. Jobs that already passed get
   no runner. A final aggregator job counts "skipped" as passed for required checks. On CircleCI the plan becomes a
   setup workflow with a continuation.
3. **Never skip on doubt.** If the pass-record store is unreachable or returns garbage, everything runs. Skipping is an
   optimisation and must never fail or block a build.
4. **Trustworthy pass records.** Fork pull requests can't write them. A forced rerun never needs caches deleted by hand.
5. **Readable, deterministic output.** Generated files are committed and byte-for-byte reproducible. Provider features
   cigen doesn't model stay available as escape hatches and are passed through untouched, never dropped.
6. **Fail fast with a fix.** Unknown keys are errors with a suggestion. Errors are available as JSON and say what to do
   next. No silent defaults.
7. **Built for agents.** Docs as plain Markdown with `.md` copies and `llms.txt`, an `install.md` an agent can be pointed
   at, skills shipped with the CLI, a strict published JSON schema, and `cigen adopt` to propose a config from existing
   workflows.

## Pass-record stores

Pluggable behind one trait, with the GitHub Actions cache as the zero-setup default:

- GitHub Actions cache (exact-key markers; limited by branch scoping and 7-day eviction).
- Redis, S3/R2 and other self-hosted stores.
- **A free hosted store on visualci.com.** Sign up for a free VisualCI account with GitHub and create an API token.
  Every key is scoped by account, so accounts can't overwrite each other's records. Records hold hashes, job names and
  who wrote them (ref, commit, run link), never code. It fixes the GitHub cache's problems: visible across branches, no
  7-day eviction, batch lookup, and history that answers "why did this run?". The protocol is open so anyone can run
  their own.
  Signed in, the account has a page showing recent records and usage, with **Purge all** (the next run starts fresh)
  and purging by job, path or key prefix.

## Config: one schema, two layouts

Decided December 2026.

- **One schema.** A config is one document. `cigen.yml` holds all of it; `.cigen/` is the same document split into
  files, which the loader merges back into that shape before anything reads it: `config.yml` (and `config/*.yml`
  fragments) for the top level, `workflows/<name>.yml` or `workflows/<name>/config.yml` for a workflow's settings,
  `workflows/<name>/jobs/<job>.yml` for jobs, `commands/<name>.yml` for commands. A repo with both layouts, or a key
  defined in two files, is an error.
- **Strict.** Unknown keys are errors that name the file, the key and the closest valid key. Keys for features that
  were never built (`docker_build`, `architectures`, `resource_classes`, `vars`, `caches`, `output_path`, `dynamic`)
  are errors too, until a module implements them.
- **Escape hatches per provider.** Anything only one provider understands goes in a `github:` or `circleci:` block, at
  the top level, in a workflow or in a job. When cigen generates for a provider, that provider's block is merged in as
  if its keys were written beside it, untouched; other providers never see it. GitHub's `on:`, `permissions` and
  `concurrency` live in the workflow's `github:` block; CircleCI's `resource_class`, `parallelism`, `parameters` and
  `orbs` in `circleci:` blocks.
- **Names.** `needs` for dependencies, `inputs` for what a job's result depends on (globs, or `@group` references),
  top-level `input_groups`. `requires`, `source_files`, `source_file_groups`, `skip_if`, `trigger`, `runner` and the
  `environment` alias for `env` are removed.

```yaml
# cigen.yml
provider: github
input_groups:
  rust: ['src/**/*.rs', 'Cargo.toml', 'Cargo.lock']
workflows:
  ci:
    github:
      on: { pull_request: {}, push: { branches: [main] } }
    jobs:
      test:
        image: rust:latest
        inputs: ['@rust', 'tests/**']
        steps:
          - run: cargo test
```

## Modules

Modules remove the boilerplate every repo pastes: Rust toolchains and caches, pnpm and Node, Ruby and Bundler,
Playwright, Docker builds with content-based tags, release matrices, deploys, VisualCI uploads. Each module ships its
docs, an agent skill and golden fixtures, and contributes the inputs it knows about (a Rust module adds
`rust-toolchain.toml` and `Cargo.lock`). Modules are listed in a catalogue that CI validates.

Designed December 2026, not built yet.

### Using a module

A job lists its modules under `modules:`. Each item is a module's name, or a one-key map from the name to its
parameters:

```yaml
jobs:
  check:
    image: ubuntu-latest
    modules:
      - rust: { components: [clippy] }
      - node: { path: docs }
    inputs: ['src/**', 'docs/src/**']
    steps:
      - run: cargo clippy --all-targets -- -D warnings
      - run: pnpm --dir docs build
```

- A module adds steps after the checkout and the skip check (a skipped job runs none of them) and before the job's own
  steps, and can add steps after them (CircleCI's `save_cache`). Modules expand in the order listed; the steps they add
  after the job's steps come in reverse order.
- Parameters are strict like the rest of the config: an unknown module or parameter is an error that names the closest
  valid one, and a wrong type says which type is expected. A module can appear twice in a job only with different
  `path`s.
- `packages:` is removed and becomes a renamed-key error ("`packages` is now `modules`"). The GitHub provider's
  hard-coded cargo and pnpm cache steps for `packages: [rust]` and `[node]`, and the protocol's `packages` and
  `package_specs` fields, go with it.
- `uses:` keeps meaning the provider's own reference (a GitHub action) and is passed through. A module is never named
  with `uses:`, so `uses: actions/setup-node@…` and `modules: [node]` can't be confused.
- Later modules that work at a point among the steps (a Docker build, a VisualCI upload) would be a step,
  `- module: docker/build` with `with:`, and modules that create jobs (release matrices, deploys) a top-level key.
  Neither is in the first build.

### What a module is and where it lives

Modules are built into the cigen binary and written in Rust, one directory each:

```text
src/modules/
  mod.rs        the Module trait and the registry, in a fixed order
  rust/
    mod.rs      parameters (a serde struct with deny_unknown_fields), inputs, expansion, unit tests
    README.md   user docs: what it does, every parameter, the output for each provider
    SKILL.md    the agent skill: frontmatter `name` and `description`, then when and how to use it
  node/
  ruby/
```

Rust rather than YAML files because the first modules need logic: choosing npm, pnpm or Yarn from `packageManager` or
the lockfile, reading `rust-toolchain.toml`, failing with a fix when no version is pinned. A YAML module format would
need conditions and substitution, which is the template language the October 2025 rewrite removed. Rust gives typed
parameters and unit tests without a new language. Users write their own reusable steps with `commands:`. No remote
registry is planned; if one comes, its modules would be data pinned by content hash in a lockfile, hashed as below.

**Versions.** Modules carry no version in the config: the cigen release pins them. A breaking parameter change becomes
a strict-schema error with a fix, listed in the release notes. `name@version` stays free for a registry.

**A module's change reaches the job's hash.** For each module a job uses, `cigen hash --job` adds a config entry
`module:<position>:<name>`: the canonical JSON of the module's resolved parameters (defaults filled in, detected values
such as the package manager included) and its expansion for every provider the config names. Any change to what a job
runs (a new step, a bumped action pin, another install command) changes the hash and reruns the job; a cigen upgrade
that changes nothing a job runs keeps its passes. The job's own definition, `modules:` included, is hashed already.

That hash is honest only when the cigen that hashes in CI is the one that generated the committed workflow: a newer
workflow hashed by an older binary would hash steps it isn't running. So the generated skip step passes the digest of
the job's module expansions it was generated with (`cigen hash --job check --modules-digest <digest>`), and `cigen hash`
compares it with its own: on a mismatch it says so and the job runs (principle 3). The planner job will do the same
for every job, after the drift check.

**Action pins.** Every action a module emits is pinned to a full commit SHA. A moving tag (`@v7`) can be moved upstream
without changing any hash, the same false skip as a moving image tag. Each module's README lists the release behind
each SHA, and `scripts/update-module-pins.sh` looks up the latest releases and rewrites the pins; the expansion changes,
so the jobs that use them rerun, which is right.

### What a module expands into

Expansion runs in the core, after loading and before the config is converted for a provider:
`expand(params, provider, project) -> Expansion { before: Vec<Step>, after: Vec<Step> }`. It produces ordinary steps:
`run` steps wherever a shell command does the job, so both providers share them, and provider-native steps otherwise (a
GitHub `uses:` step, a CircleCI `restore_cache`). Providers receive plain steps and need no knowledge of modules.

It stays deterministic because expansion is a pure function of the parameters and the project files it reads
(`rust-toolchain.toml`, `package.json`, which lockfiles exist). It builds steps in a fixed order with ordered maps and
reads neither the environment nor the clock. The golden tests generate each fixture twice, as for everything else.

The `rust` module with default parameters, in a project with `rust-toolchain.toml`:

```yaml
# GitHub Actions
- name: Install Rust toolchain
  run: rustup toolchain install # installs what rust-toolchain.toml names
- name: Cache cargo
  uses: Swatinem/rust-cache@<commit SHA of v2.9.3>
# … the job's steps

# CircleCI
- run:
    name: Install Rust toolchain
    command: rustup toolchain install
- restore_cache:
    keys:
      - cargo-v1-{{ arch }}-{{ checksum "rust-toolchain.toml" }}-{{ checksum "Cargo.lock" }}
      - cargo-v1-{{ arch }}-{{ checksum "rust-toolchain.toml" }}-
# … the job's steps
- save_cache:
    key: cargo-v1-{{ arch }}-{{ checksum "rust-toolchain.toml" }}-{{ checksum "Cargo.lock" }}
    paths: [~/.cargo/registry, ~/.cargo/git, target]
```

### The inputs modules contribute

Each toolchain file belongs to a family, defined in the core (`src/inputs/`) whether or not a module exists for it. A
family's pins and lockfiles are looked for in the project root and at a module's `path`:

- **rust**: `rust-toolchain`, `rust-toolchain.toml` and `Cargo.lock`; used by `cargo`, `cargo-*`, `rustc`, `rustup`,
  `rustfmt` and `cross`.
- **node**: `.nvmrc`, `.node-version`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`, `bun.lock`, `bun.lockb` and
  `package.json`'s `packageManager`; used by `node`, `npm`, `npx`, `pnpm`, `pnpx`, `yarn`, `bun`, `bunx` and `corepack`.
- **ruby**: `.ruby-version` and `Gemfile.lock`; used by `ruby`, `gem`, `bundle`, `bundler`, `rake`, `rails`, `rspec`,
  `rubocop` and `irb`.
- **python**: `.python-version`, `Pipfile.lock`, `poetry.lock` and `uv.lock`; used by `python`, `python3`, `pip`,
  `pip3`, `pipenv`, `poetry`, `uv`, `uvx` and `pytest`.
- **go**: `.go-version` and `go.sum`; used by `go` and `gofmt`.
- **java**: `.java-version`; used by `java`, `javac`, `mvn` and `gradle`.
- **php**: `composer.lock`; used by `php` and `composer`.
- **terraform**: `.terraform-version`; used by `terraform`.

`.tool-versions`, `mise.toml` and `.mise.toml` can pin any tool and put shims in front of every command, so they stay
in every job.

The rules, each erring towards including:

1. **By default every job gets every family's files** in the project root, with or without modules. Adding
   `modules: [rust]` to get a toolchain and a cache never changes when a job skips.
2. **A module adds its family's files and its own** (listed per module below), at its `path` and at the project root.
3. **Narrowing is a separate opt-in**: `narrow_inputs: true` at the top level sets the default for every job, and a
   job's own `narrow_inputs` overrides it. A narrowed job gets only the families of its modules (rule 2) and those
   from rules 4 and 5. The docs and the key's error text state the trade-off plainly: a narrowed job reruns less often,
   and it skips wrongly if one of its tools starts another toolchain's tools without cigen seeing it (a Rust test that
   shells out to `pnpm`).
4. **A narrowed job gets every family whose commands it visibly runs.** cigen reads the command words of its run
   steps, of the commands it uses, of the shell scripts those run, and of its local actions. A narrowed job with
   `modules: [rust]` and a step `node scripts/report.js` still gets `.nvmrc` and `pnpm-lock.yaml`. When a job runs a
   Node package manager, the scripts in its `package.json` files are read the same way, because `pnpm build` runs
   whatever the `build` script says.
5. **Anything cigen can't see into gives a narrowed job every family**: a command word that is neither a family's
   command nor on a short list of neutral commands (shell builtins and keywords, coreutils, `git`, `curl`, `tar`,
   `jq`); a script that isn't `sh` or `bash` (`bin/rails`, a Python file); `make`, `task`, `just`, `docker`, `eval`
   and `bash -c`; a GitHub action that isn't on a known list (`actions/checkout`, `actions/cache` and the artifact
   actions are neutral, `actions/setup-node` is node, `ruby/setup-ruby` is ruby); a CircleCI step other than
   `checkout` and the cache, workspace and artifact steps.

```yaml
narrow_inputs: true # every job: only the toolchains it declares or visibly runs
workflows:
  ci:
    jobs:
      fmt:
        modules: [rust]
        steps: [{ run: cargo fmt --check }] # gets the rust family only
      e2e:
        narrow_inputs: false # its tests start other toolchains' tools: every family
        modules: [rust]
        steps: [{ run: cargo test --test e2e }]
```

Command words are the first word of each line and the first after `&&`, `||`, `;`, `|`, `(`, `$(`, a backtick, `then`,
`do`, `else` and `!`, after prefixes such as `sudo`, `env`, `exec`, `time`, `timeout <n>`, `xargs` and `nohup`, skipping
`VAR=value` assignments, with continued lines joined. A misreading errs safe: a word wrongly taken for a command is
unknown, so the job gets every family, and a family's command anywhere in a step's text counts for that family even
outside a command position.

What narrowing still can't see: a tool that starts another toolchain's tools. Turning it on says a job's tools are its
modules' toolchains plus what it visibly runs; where that isn't true, set `narrow_inputs: false` on the job, list the
other module, or add the files to `inputs`. `cigen explain <job>` shows, for each family, whether the job got its files
and why (the default, a module, a command word and where it is, something opaque, or narrowed away).

### The catalogue

The registry in `src/modules/mod.rs` is the catalogue. `tests/module_catalogue.rs` checks that every module:

- has `README.md` and `SKILL.md`, the skill's frontmatter `name` matching the module and with a `description`;
- documents exactly its parameters in its README's parameter table (the names come from the module's `parameters()`
  metadata, which also drives its error messages);
- has a golden fixture, `integration_tests/module_<name>/`, that generates every provider it supports;
- emits only actions pinned to commit SHAs;
- expands with default parameters into a GitHub workflow that mockci's strict parser loads.

The index, `src/modules/README.md` (each module's name, summary, family, providers and parameters), is generated from
the registry and checked like a golden file (`CIGEN_UPDATE_GOLDEN=1`). The cigen.dev docs and the skills shipped with
the CLI come from the module directories; `cigen modules list` and `cigen modules show <name>` belong to the agent tools.

Every module has scenarios in `tests/module_scenarios.rs`: changing an input the module contributes reruns a job that
uses it; without `narrow_inputs`, changing another family's lockfile reruns it; with `narrow_inputs: true`, the same
change leaves it skipped, and reruns it once a step visibly runs that family's command or anything opaque. mockci runs `run` steps on the host, so the scenarios stub the setup
actions (`Simulator::stub_action`) and put fake `rustup`, `pnpm` and `bundle` commands first on the `PATH`, which needs a
small mockci addition.

### The first modules

**`rust`**: installs the toolchain and caches cargo's downloads and `target/`.

| Parameter    | Default                                                             | Meaning                                                                    |
| ------------ | ------------------------------------------------------------------- | -------------------------------------------------------------------------- |
| `toolchain`  | what `rust-toolchain.toml` or `rust-toolchain` names, else `stable` | a channel or version; setting it when a file exists is an error (two pins) |
| `components` | `[]`                                                                | added to the file's, such as `[clippy, rustfmt]`                           |
| `targets`    | `[]`                                                                | added to the file's, such as `[x86_64-unknown-linux-musl]`                 |
| `cache`      | `true`                                                              | cache the cargo registry, git dependencies and `target/`                   |
| `path`       | `.`                                                                 | the workspace root, where `Cargo.lock` is                                  |

- Inputs: the rust family, `Cargo.toml`, every tracked `**/Cargo.toml`, `.cargo/config.toml` and `.cargo/config`.
- Both providers: a run step, `rustup toolchain install` (from the file, or with `--profile minimal`, `-c` and `-t` for
  a channel), then `rustup component add` and `rustup target add` for extra components and targets on a file's
  toolchain. GitHub's runners and the Rust images ship rustup.
- GitHub caches with `Swatinem/rust-cache` (`workspaces: <path>`); CircleCI with `restore_cache` and `save_cache`,
  keyed by `{{ arch }}`, the toolchain file and `Cargo.lock`, with a prefix fallback.

**`node`**: Node, a package manager, a frozen install and its download cache.

| Parameter         | Default                                                                         | Meaning                                           |
| ----------------- | ------------------------------------------------------------------------------- | ------------------------------------------------- |
| `version`         | `.nvmrc` or `.node-version` at `path` or the root, else an error                | a version, or `preinstalled` for the image's Node |
| `package_manager` | `package.json`'s `packageManager`, else the one lockfile present, else an error | `npm`, `pnpm` or `yarn` (Bun later)               |
| `install`         | `true`                                                                          | run a frozen install                              |
| `cache`           | `true`                                                                          | cache the package manager's downloads             |
| `path`            | `.`                                                                             | the directory holding `package.json`              |

- Inputs: the node family, `package.json`, every tracked `**/package.json`, `pnpm-workspace.yaml`, `.npmrc`,
  `.yarnrc.yml`, `.yarnrc`, `.yarn/patches/**`, `.yarn/releases/**` and `patches/**`.
- pnpm and Yarn need a version in `packageManager` (Corepack's convention); without one, generation fails and says to
  add it. Two lockfiles without `packageManager` is an error that names both.
- Install commands: `npm ci`, `pnpm install --frozen-lockfile`, `yarn install --immutable` (Yarn 2+) or
  `yarn install --frozen-lockfile` (Yarn 1), prefixed with `cd <path> &&` when `path` isn't `.`.
- GitHub: `pnpm/action-setup` for pnpm, then `actions/setup-node` with `node-version-file` or `node-version`,
  `cache: <package manager>` and `cache-dependency-path` set to the lockfile, then the install.
- CircleCI: Node comes from the job's image. When the image is `cimg/node` or `node` and its tag doesn't start with the
  pinned version, generation fails and says which to change; any other image needs `version: preinstalled`. Then the
  package manager at the `packageManager` version, `restore_cache` keyed by `{{ arch }}` and the lockfile, the install,
  and `save_cache` of a fixed store directory.

**`ruby`**: Ruby, Bundler, a frozen `bundle install` and the gem cache.

| Parameter | Default                                                                  | Meaning                                           |
| --------- | ------------------------------------------------------------------------ | ------------------------------------------------- |
| `version` | `.ruby-version` or `.tool-versions` at `path` or the root, else an error | a version, or `preinstalled` for the image's Ruby |
| `install` | `true`                                                                   | run `bundle install` with the lockfile frozen     |
| `cache`   | `true`                                                                   | cache installed gems                              |
| `without` | `[]`                                                                     | Bundler groups to leave out (`BUNDLE_WITHOUT`)    |
| `path`    | `.`                                                                      | the directory holding the `Gemfile`               |

- Inputs: the ruby family, `Gemfile`, `gems.rb`, `gems.locked`, `*.gemspec` and `.bundle/config`.
- GitHub: `ruby/setup-ruby` with `working-directory: <path>`, `bundler-cache` when installing with the cache (it runs
  a frozen install and caches it), `ruby-version` only when set as a parameter (it reads the version files itself), and
  `BUNDLE_WITHOUT` in the step's env. Installing without the cache adds a run step, `bundle install`, with
  `BUNDLE_FROZEN=true`.
- CircleCI: Ruby from the image, checked against the pin as for Node (`cimg/ruby`, `ruby`); `restore_cache` keyed by
  `{{ arch }}`, the Ruby version file and `Gemfile.lock`; `bundle config set --local path vendor/bundle`, `frozen true`
  and `without`, then `bundle install`; `save_cache` of `vendor/bundle`.

### Building it

Small pull requests, each with its tests and STATUS.md:

1. The `modules:` key, the registry, parameter validation and errors, expansion before conversion, the hash entry, and
   the `rust` module with its fixtures and scenarios. `packages:` becomes a renamed-key error, and the
   protocol's `packages` and `package_specs` fields and the GitHub provider's package cache steps are removed.
2. Families and the `narrow_inputs` opt-in (`src/inputs/`), with scenarios for each rule above.
3. The `node` module.
4. The `ruby` module.
5. cigen's own `.cigen/` moves to `modules: [rust]` and `modules: [node]`.

## Testing: the mock CI platform

An in-house, test-only CI simulator, so bugs like the constant skip-cache key are caught before users hit them:

- Models the provider behaviour cigen relies on: `${{ }}` expressions, `needs`, `if`, job outputs, cache scoping by
  branch, exact and prefix cache hits, eviction, fork permissions, and CircleCI's setup workflows and `$BASH_ENV` (built: MOCK_CI.md, "CircleCI mode").
- Runs generated steps as real shell commands and records pipelines, workflows, jobs, cache hits and skips in SQLite.
- Scenario tests assert behaviour across runs ("change only a Rust file: clippy must run"; "a fork writes no pass
  record"; "after a merge, `main` reuses the pull request's results for the same tree").
- A conformance job runs the same scenarios on real GitHub Actions and Blacksmith and compares results, so the mock
  can't drift into encoding our own misunderstandings.
- It stays a test harness: no UI, no scheduler, no remote runners.

## Installing cigen on the runner

Generated workflows download the release that generated them and check it against the release's `.sha256`. That
catches a corrupt or truncated download, but the checksum comes from the same release, so it can't tell a replaced
release from a real one (STATUS known problem 19). Two ways to check where the binary came from:

- GitHub artifact attestations: `release.yml` attests each archive, and the install step checks the attestation.
- `cigen generate` embeds the expected checksums of its own released version (four, one per target) in the step, so
  the release's own `.sha256` is no longer trusted.

## Order of work

1. Clean up (done December 2026): Woodpecker removed, skip key fixed, deterministic output, golden tests, truthful docs.
2. The mock CI harness (first version done December 2026: [MOCK_CI.md](MOCK_CI.md)).
3. One schema in two layouts (above), then automatically derived inputs, then modules.
4. The planner job for GitHub Actions and the pass-record store trait (GitHub cache, Redis, S3, VisualCI).
5. Agent tools: `plan`, `explain`, `expand`, the published schema, JSON errors.
6. First users: cigen's own CI on GitHub Actions, then VisualCI on Blacksmith.
7. The hosted pass-record API in VisualCI.
8. A redesigned homepage on cigen.dev with docs at `/docs/`, agent-friendly throughout.
9. CircleCI parity, then other projects.

## Not building

Runners or compute, Docker layer or dependency caches, build-artifact caches, test selection inside a job, test
analytics, flaky-test tracking, merge queues, local CI runners, or a CI platform of our own.

## DocSpring

cigen began as an attempt to extract and open source DocSpring's Ruby CircleCI generator, which already does
content-hash skipping in a setup workflow, automatic job fingerprints, skip reports and contract tests. That generator
is the design reference for cigen's skipping. DocSpring migrates last, and only if cigen beats its generator on merit,
but everything is built so that migration stays possible: CircleCI setup workflows and continuations, generation-time
conditions, approval jobs, multi-architecture jobs, self-hosted runner routing and per-job contexts must all fit the
model. DocSpring's configuration is private: describe ideas from it, never copy its code or config into this repo.
