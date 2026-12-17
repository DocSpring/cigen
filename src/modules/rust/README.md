# `rust` module

Installs the Rust toolchain your project pins, adds components and targets, and caches cargo's downloads and `target/`.

```yaml
jobs:
  clippy:
    modules:
      - rust: { components: [clippy] }
    inputs: ['src/**']
    steps:
      - run: cargo clippy --all-targets -- -D warnings
```

## Parameters

| Parameter     | Default                                                             | Meaning                                                                                                                                                                                              |
| ------------- | ------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `toolchain`   | what `rust-toolchain.toml` or `rust-toolchain` names, else `stable` | a channel or version, or `msrv` for `rust-version` in `Cargo.toml` (GitHub); with a toolchain file, this job uses it instead (`RUSTUP_TOOLCHAIN`)                                                    |
| `components`  | `[]`                                                                | components to add, such as `[clippy, rustfmt]`                                                                                                                                                       |
| `targets`     | `[]`                                                                | targets to add, such as `[x86_64-unknown-linux-musl]`                                                                                                                                                |
| `cache`       | `true`                                                              | cache the cargo registry, git dependencies and `target/`                                                                                                                                             |
| `path`        | `.`                                                                 | the workspace root, where `Cargo.toml` and `Cargo.lock` are                                                                                                                                          |
| `save_branch` | the repository's default branch                                     | GitHub: the only branch that saves the cargo cache; other branches restore it. `"*"`: every branch saves (GitHub only)                                                                               |
| `tools`       | `[]`                                                                | GitHub: cargo tools to install with `taiki-e/install-action`, such as `[cargo-hack, cargo-deny@0.18]`; one without an exact version gets the newest release it takes in, which the job's hash covers |

The toolchain file is the one rustup reads: the nearest `rust-toolchain` or `rust-toolchain.toml` in `path` or a
directory above it, up to the project root. Two files in one directory are an error. A job's `toolchain:` beside a
file wins for that job: the install step sets `RUSTUP_TOOLCHAIN`, which rustup reads before any toolchain file, so a
nightly job for `cargo fmt`'s unstable options can sit beside a pinned stable (`toolchain: nightly`, hashed as the
nightly's date).
The file must name a `channel`: without one, rustup uses whatever default toolchain the runner has, which nothing can
hash, so a file with only `components` (or a custom `path` toolchain) is an error. `rustup toolchain install` keeps a
channel the runner already has, so the step updates it too: after a stable release the job builds with the release
its hash covers (for an exact version the update does nothing).

`toolchain: msrv` installs the crate's minimum supported Rust version: `rust-version` from `[package]` in `path`'s
`Cargo.toml`, or from the workspace's `[workspace.package]` when the crate inherits it (`rust-version.workspace = true`)
or `path` holds a virtual manifest. cigen reads it again each time it hashes the job, from the commit being hashed, and
the hash step hands it to the install step through an environment variable. A bump to `rust-version` reruns the job,
which installs the new version, without a regenerate. A `rust-version` without its patch (`1.75`) floats on that
line's patch releases, as `toolchain: 1.75` does. A `Cargo.toml` with no `rust-version` is an error that names the
file and says what to add, and so is a value that isn't a plain version. GitHub Actions only: CircleCI has no hash step
to hand the version on, so it refuses `msrv` (name the version there, as in `toolchain: 1.75`).

```yaml
# fragment
modules:
  - rust: { toolchain: msrv }
```

In a [`matrix:` job](/docs/jobs/#matrix), `toolchain: '${{ matrix.rust }}'` gives each instance its own toolchain.
Each value is checked like a literal one, and each instance's hash covers its own, so changing one entry reruns only
that entry. A floating value resolves per instance, so a new stable release reruns only the `stable` instance.

## Cargo tools

`tools:` lists cargo subcommands and other tools for `taiki-e/install-action` to install, after the toolchain and the
cache, in one step. Name each one as install-action does:

```yaml
# fragment
modules:
  - rust:
      {
        components: [clippy],
        tools: [cargo-hack, cargo-deny@0.18, cargo-nextest@0.9.100],
      }
```

A tool with an exact version (`cargo-nextest@0.9.100`) is installed as written. A tool with no version gets the newest
stable release, and a line (`cargo-deny@0.18`) the newest stable release in that line. cigen resolves those releases
when it hashes the job, the way it resolves `toolchain: stable`, and the job installs the release its hash covers, so
a new release of the tool reruns the job. Changing a tool's version reruns it too. The releases come from
install-action's own manifest of the tool, at the commit cigen pins install-action to. A tool install-action has no
manifest of is one it installs with cargo-binstall, so its releases come from the crates.io index; a yanked release
doesn't count. cargo-binstall downloads a prebuilt binary when the crate publishes one for the runner, and otherwise
builds the tool from source with `cargo install`, which can add minutes to the job. A tool install-action has a
manifest of downloads prebuilt on the platforms its manifest lists. If neither list has the tool, or the fetch fails, the job runs, with a warning, and install-action gets
the tool as written.

install-action runs on GitHub Actions only, so CircleCI refuses `tools:`: install the tools in a step there
(`cargo install --locked cargo-hack@0.6.48`).

## What it adds to a job

Both providers get a run step that installs the toolchain (GitHub's runners and the Rust images ship rustup). With
a toolchain file it runs `rustup toolchain install`, then `rustup update --no-self-update` on the active toolchain and
`rustup component add` for the extra components; without one, `rustup toolchain install stable --profile minimal
--component clippy` and `rustup default stable`. With `path`, the step starts with `cd <path>`.

rustup can fail on a runner image that already holds part of the toolchain ("detected conflict:
'bin/cargo-clippy'"), or finish with a tool missing ("'cargo' is not installed for the toolchain"). So after
installing, the step runs `rustc`, `cargo` and the tools of the components the job asked for (`cargo-clippy`,
`rustfmt`, `rust-analyzer`, `cargo miri`) through `rustup run`. If the install or a tool fails, it prints a warning,
uninstalls the toolchain, and installs it once more. When the uninstall fails too, it removes the toolchain's directory
under `toolchains/`, never for a name that starts with `.` or holds a `/` (the module refuses such a `toolchain:`). If
the second attempt fails as well, the step fails with "<toolchain> still isn't installed whole after a second
attempt".

The cache, when `cache` is true:

- **GitHub Actions**: `Swatinem/rust-cache`, with `workspaces: <path> -> target` when `path` isn't `.`, and `save-if`
  true only on a `push`, `workflow_dispatch` or `schedule` run of `save_branch` (unset, the repository's default
  branch), or the `closed` run of a pull request merged into it. Every ref restores; open pull requests, merge groups
  and other branches save nothing, so their `target/` doesn't evict `save_branch`'s from the repository's 10 GB cache.
  `save_branch: "*"` (quoted) lets every branch save, pull requests and merge groups included, still never under
  `pull_request_target`, `issue_comment` or `workflow_run`; CircleCI refuses it. rust-cache's key is its own, unchanged.
- **CircleCI**: `restore_cache` before the job's steps and `save_cache` after them, keyed by the architecture, the
  toolchain file (or the channel) and `Cargo.lock` (or `Cargo.toml` when there's no lockfile), with a fallback to the
  newest cache for the same toolchain. From `~/.cargo` it saves only what the
  [Cargo book](https://doc.rust-lang.org/cargo/guide/cargo-home.html#caching-the-cargo-home-in-ci) lists:
  `registry/index`, `registry/cache` and `git/db`. It also saves `<path>/target`, pruned first, as rust-cache prunes
  on GitHub: `cargo clean --workspace` (on Cargo before 1.93, which
  [added it](https://doc.rust-lang.org/cargo/CHANGELOG.html#cargo-193-2026-01-22), `cargo clean -p` for each workspace
  member) and the
  `incremental` folders go, so `target/` holds the dependencies' builds and stops growing. A restored build of a
  workspace crate could otherwise count as fresh for a source with an older file time. A step after the restore sets
  `CARGO_INCREMENTAL=0` unless the job sets it, as rust-cache does: incremental state is never saved.

## Inputs

Cargo reads the workspace's `Cargo.toml` and `Cargo.lock` and every `.cargo/config.toml` from the crate up to the
root, and rustup the nearest toolchain file, so the module adds `Cargo.toml`, `Cargo.lock`, `rust-toolchain`,
`rust-toolchain.toml`, `.cargo/config.toml` and `.cargo/config` in `path` and in every directory above it, up to the
project root, to the hash of every job that uses it. It also adds the same files at any depth under `path`, since a
step can `cd` into a nested workspace (a fuzz crate) that reads its own lockfile, config and toolchain file, and the
toolchain file it found. Its parameters and the steps it adds go into the hash too, so a job reruns when either changes.

Without a `Cargo.lock` in `path` or a folder above it (a library that doesn't commit one), cargo picks the dependencies'
versions when the job runs: the newest each requirement in `Cargo.toml` allows. Changing a requirement reruns the job,
but a dependency's new release changes nothing cigen hashes, so a job that passed keeps skipping while the crates it
would now build differ. `cigen validate` notes each workspace without a lockfile (code `lockfile_missing`), and
`cigen explain` notes it beside the `Cargo.lock` line. Commit the lockfile, or rely on a scheduled
run (`triggers: schedules`), which runs every job. The note changes no hash.

A toolchain that moves (`stable`, `beta`, `nightly`, or a version without its patch, such as `1.80`), from `toolchain:`
or the toolchain file, is resolved when the job is hashed: cigen fetches what the channel points to now from
`static.rust-lang.org` and hashes that, so a new Rust release reruns the job. An exact toolchain (`1.80.1`,
`nightly-2026-12-01`) isn't fetched. If the fetch fails, the job runs.

## Pinned actions

| Action                   | Release | Commit                                     |
| ------------------------ | ------- | ------------------------------------------ |
| `Swatinem/rust-cache`    | v2.9.3  | `d1527c8f67ef9af357290475d4af4b0fab8f12e0` |
| `taiki-e/install-action` | v2.91.1 | `062d82859d20a0f57c83c675991076a8024f2d02` |
