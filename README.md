# cigen

**Fast CI for complex projects, from a small config.** Docs: [cigen.dev](https://cigen.dev/)

You write your jobs once, in a `cigen.yml` or split across a `.cigen/` directory, with modules for the toolchains,
caches and services every job repeats. `cigen generate` writes the native GitHub Actions workflows or CircleCI config,
which you commit next to it. A job whose inputs already passed doesn't run again.

```toml title="Cargo.toml"
[package]
name = "app"
version = "0.1.0"
edition = "2024"
```

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      clippy:
        modules:
          - rust: { components: [clippy] }
        inputs: ['src/**']
        steps:
          - run: cargo clippy --all-targets -- -D warnings
      test:
        modules: [rust]
        inputs: ['src/**', 'tests/**']
        steps:
          - run: cargo test --locked
```

That's the whole config: the module writes the toolchain install and the cache keys, and cigen writes the skip logic.
cigen's own CI keeps under 500 lines of config in [.cigen/](.cigen/) and generates over 1,200 lines of workflows and
scripts from it.

## What cigen does

- **Less config for complex CI.** Modules replace the setup you paste into every job, and the generated files are
  plain, deterministic provider config: the same config always gives the same bytes.
- **Fast by default.** Modules cache toolchains and dependencies under the right keys. Planned: the smallest checkout
  each job needs, and on self-hosted runners, a local clone that fetches only the missing commits.
- **Skips work that already passed.** cigen hashes everything a job depends on, and a job whose hash already passed
  skips. With the planner on GitHub Actions, it never starts a runner.
- **Built for agents.** A strict schema, errors that say what to write instead, and local answers in a second:
  `cigen plan`, `explain` and `expand`.
- **Planned: a best-practices linter for CI.** `cigen analyze` will read any repository's CI, with cigen or without, and
  list the optimisations it's missing as JSON a coding agent applies itself. A scheduled job can rerun it and report new
  suggestions as the rules grow. Its rules will be files in this repository, so anyone can add one.

## Modules

A module is the setup you paste into every job: installing a toolchain, caching its downloads, and the files that setup
depends on. One line replaces it. The `rust` module installs the toolchain your project pins, caches cargo's downloads
and build output, and adds `Cargo.toml`, `Cargo.lock` and the toolchain file to the job's hash. The `node` module does
the same for Node with npm, pnpm or Yarn, and the `playwright` module installs Playwright's browsers and system packages
with both cached. The `services` module (Postgres, Redis, MySQL), the `ruby` module (Ruby and Bundler) and the `kache`
module, which caches Rust compiles with [kache](https://github.com/kunobi-ninja/kache), are new in 0.2.1.
[Modules](https://cigen.dev/docs/modules/) has each one's settings.

## Skipping work that already passed

You list the files a job reads under `inputs`, as globs or named groups. In CI, cigen hashes them and looks the hash up;
when it already passed, the job reports success without running its steps. Push a commit that only changes the README,
and `cargo test` never starts. Change a file under `src/` and the job runs again. cigen adds everything else a job
depends on that it can find:

- the job's own definition, its workflow's settings and cigen's version;
- the hashes of the jobs it `needs`, so a change that reruns `build` reruns the tests after it too;
- the commands, services and modules the job uses;
- scripts and local actions its steps name (`sh scripts/check.sh`, `uses: ./.github/actions/setup`);
- every tracked `package.json`, since its scripts are what `npm run` runs;
- lockfiles and toolchain pins (`rust-toolchain.toml`, `.nvmrc`);
- what a floating Rust channel (`stable`, `nightly`) or a loose Node version (`22`, `lts/*`) points to today, so a new
  release reruns the jobs that use it.

A job that skips when its inputs changed would turn a real failure into a green check, so every rule errs towards
including too much. In a git repository only tracked files count, so build output never changes a hash.
[How skipping works](https://cigen.dev/docs/skipping/) covers the planner, CircleCI and the limits.

## Built for coding agents

cigen is designed for coding agents to write and fix, so its config is strict. An unknown key is an error that names
the file and the key, and says what to write instead:

```yaml
# cigen.yml
# error: `requires` is now `needs`
provider: github
workflows:
  ci:
    jobs:
      test:
        image: rust:latest
        requires: [build]
        steps:
          - run: cargo test
```

- `cigen validate --format json` reports every problem at once as data: file, line, key path, message and fix.
- JSON Schemas for every config file are in [schemas/v1/](schemas/v1/), for editors and agents that validate as they
  write.
- The docs are Markdown for agents too: [llms.txt](https://cigen.dev/llms.txt),
  [llms-full.txt](https://cigen.dev/llms-full.txt), and [install.md](https://cigen.dev/install.md), a setup guide an
  agent can follow from start to finish.
- Generated files say so in their header, with the command that regenerates them.

## Install

On Linux or macOS:

```sh
curl -fsSL https://cigen.dev/install.sh | sh
```

It installs `cigen` and its two provider plugins, which cigen finds beside its own binary, into `~/.local/bin` after
checking the release's SHA-256. [Install](https://cigen.dev/docs/install/) covers versions, Docker and building from
source. Then follow the [quick start](https://cigen.dev/docs/quick-start/).

## Status

cigen is early, and being rebuilt in the open. Today it loads one config in two layouts (a `cigen.yml`, or a `.cigen/`
directory with a file per job), generates the same GitHub Actions and CircleCI config on every run, and
has `cigen validate`, `explain`, `expand`, `plan`, `replay` and `hash`, and the `rust`, `node`, `playwright`,
`services`, `ruby` and `kache` modules.

Skipping on GitHub Actions is tested end to end in a simulator of GitHub's runner. The generated workflows download the
cigen release that generated them; v0.2.0 is the first with those archives. Skipping on CircleCI works from 0.2.1.

Planned, and not built yet: `cigen analyze`, a best-practices linter for CI, efficient checkouts by default, and a local clone for self-hosted runners
that fetches only the missing commits.

[internal_docs/STATUS.md](internal_docs/STATUS.md) lists what works and every known problem.
[internal_docs/DIRECTION.md](internal_docs/DIRECTION.md) says where cigen is going, and in what order.

## Help wanted

Run cigen against your own CI and tell us where it falls short. Open an issue for:

- a bug, or a config that should load and doesn't;
- something you'd need before you could switch;
- setup you paste into every repository, which a module could generate.

[Open an issue](https://github.com/DocSpring/cigen/issues/new/choose). cigen is maintained with AI coding agents, and
they read every issue.

## Development

```sh
pnpm install         # git hooks (lefthook) and the formatters they run
task ci              # fmt, prettier, clippy and the full test suite
```

cigen's own CI is generated by cigen from [.cigen/](.cigen/). [CONTRIBUTING.md](CONTRIBUTING.md) has the dev loop and
the rules. Agents working on this repository: start with [CLAUDE.md](CLAUDE.md).

## License

MIT
