---
title: Modules
description: Setup steps you'd otherwise paste into every job, as one line under modules. What a module adds and how it reaches the job's hash.
---

A module is setup you'd otherwise paste into every job: installing a toolchain, caching its downloads, and the inputs
that setup depends on. A job lists its modules under `modules:`, and cigen expands each into ordinary steps before a
provider sees the job.

The project in this page's examples is a Rust crate with a Node frontend:

```toml title="Cargo.toml"
[package]
name = "app"
version = "0.1.0"
edition = "2024"
```

```toml title="rust-toolchain.toml"
[toolchain]
channel = "1.85.0"
```

## Using a module

Name it, or name it with parameters:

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
      fmt:
        modules:
          - rust: { components: [rustfmt], cache: false }
        inputs: ['src/**']
        steps:
          - run: cargo fmt --check
```

A module's steps go after the checkout and the skip check, before the job's own steps. A module that saves a cache
after the job (CircleCI's `save_cache`) adds that step after the job's steps. Modules run in the order listed.

On GitHub Actions, the modules that cache (`rust`, `node`, `ruby`, `python`, `java`, `playwright` and `kache`) restore
on every ref and save only on a `push`, `workflow_dispatch` or `schedule` run of `save_branch`, and on the
`closed` run of a pull request merged into it, in a workflow whose `pull_request` trigger lists `types: [closed]`:
GitHub runs a merged pull request's `closed` event on its base branch's ref, `refs/heads/<base>`, at the merge commit
([observed](https://github.com/cigen-dev/pr-closed-ref-probe/actions/runs/48235727658)), so it saves what the base
branch now holds. Unset, `save_branch` is the repository's default branch, read from the event
(`github.event.repository.default_branch`); a branch you set is compared as written. A repository's GitHub cache holds
10 GB, and a pull request's entries count towards it though only that pull request can restore them, so pull requests
that each change a lockfile would evict the default branch's entries, which every other run restores from. Open pull
requests and merge groups restore `save_branch`'s entries instead and save nothing: an open or unmerged pull request's
ref is `refs/pull/<n>/merge` and a merge queue's `refs/heads/gh-readonly-queue/<branch>/…`, never
`refs/heads/<save_branch>`. `pull_request_target`, `issue_comment` and `workflow_run` never save, since they run on the
default branch's ref but can build a pull request's code. Set `save_branch` if your pull requests merge into another
branch; `save_branch: "*"` (quoted, since `*` alone is YAML syntax) lets every branch save, pull requests and merge
groups included, except in `kache`, whose store must come from one branch. CircleCI has no value for the default branch,
so there an unset `save_branch` is the config's [`default_branch`](/docs/configuration/#the-default-branch), `main`
unless set. The `node` and `rust` modules
don't use it on CircleCI, where every branch saves under a key the lockfile names, and refuse `"*"` there.

### Where module steps go

To run a step of the job's own first, such as installing a native library a build needs, put a `- modules:` step where
the modules' steps should go:

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      test:
        modules: [rust]
        inputs: ['src/**']
        steps:
          - run: sudo apt-get install -y libpq-dev
          - modules: [rust]
          - run: cargo test
```

`- modules: [rust]` places the modules named, in the order `modules:` lists them; `- modules: all` places every module
the job lists. A module no `- modules:` step names keeps its place before the job's own steps. Steps a module adds after
the job (a `save_cache`) stay at the end. The checkout and the skip check still come first, so a job that skips runs
none of its steps, on either side of the marker.

Where the marker is changes what the job runs, so moving it reruns the job. `cigen validate` refuses a marker that names
a module the job doesn't list, places a module twice, is in a job with no modules, or would run
a module before one it needs (`playwright` before `node`, including a `playwright` left unplaced, so first, while `node`
is placed later). A `- modules:` step has no other keys, so a CircleCI command named `modules` needs another name.

A command can hold the marker too, so a setup that several jobs share is one step:

```yaml
# cigen.yml
provider: github
commands:
  setup:
    parameters:
      drop: { type: string, default: examples }
    steps:
      - run: rm -rf << parameters.drop >>
      - modules: all
      - run: make build
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        modules: [rust]
        steps:
          - setup
          - run: cargo test
```

Each job's modules differ, so cigen puts such a command's steps into each job that uses it, its parameters filled in,
rather than rendering it as a CircleCI command; a command without the marker stays one. Each call's values are checked
first, and an error names the command and the job: a parameter the command doesn't declare, a required one the job
doesn't give, or a value its `type` (`boolean`, `integer`, `string`, `env_var_name`) or `enum` doesn't allow. Such a
command can't take a `type: steps` parameter. A job that uses it must list modules, and must call it as one of its own
steps (`- setup` or `- setup: { drop: tmp }`), not inside a `when:`; another command can't use it. On CircleCI, write
`\<<` for a literal `<<` in its steps (a here-doc), as in any CircleCI command. A value passed to it can be a CircleCI
template (`<< pipeline.git.branch >>`), as for a native command, but can't hold a `<<` CircleCI can't read as a tag, or
`<< parameters.x >>`, which would read the job's own parameter once it's in the job, nor make one with the text around
it (`<` before `< parameters.x >>`). A value that's wholly a matrix key (`'${{ matrix.soft }}'`) is checked against
each of the key's values, from the job's `matrix:` or its GitHub `strategy.matrix`; a key cigen can't read the values
of (a matrix from an expression) isn't checked. A config that generates for both GitHub and
CircleCI is filled with CircleCI's rules, so GitHub gets `\<<` as written, as it does from a native command.

A module's setup runs where it's placed, so the job's steps before the marker run without it. Place `services` (which
waits for its containers) and a toolchain module (`node`, `ruby`, `rust`) before the steps that use them: with
`- modules: all` last, setup-node, setup-ruby and the services wait run after the job's own steps.

Loading the config checks every module a job lists, so `cigen validate` reports an unknown module or parameter, a
project the module can't use (no `Cargo.toml` in its `path`), a module listed twice or before a module it needs, with
the job's file and the fix. From 0.2.1, it expands each module for every provider the config names, as `generate` does,
so a module that fails for one provider (`services` on CircleCI with no job `image`) fails `validate` too. An unknown
name suggests the closest one:

```yaml
# cigen.yml
# error: there's no module named `rsut`
provider: github

workflows:
  ci:
    jobs:
      test:
        modules: [rsut]
        steps:
          - run: cargo test
```

## Modules and the job's hash

A module changes what a job runs, so everything about it goes into the job's hash:

- its parameters, after defaults and detection (the toolchain it found in `rust-toolchain.toml`, say);
- the steps it adds, for every provider the config names;
- the files it depends on. The `rust` module adds `Cargo.toml`, `Cargo.lock`, the toolchain files and
  `.cargo/config.toml` at any depth under its `path` and in each directory above it, as cargo and rustup read them, so a
  job that uses it reruns when any of them changes, without listing them in its `inputs`.

The generated hash step also passes `--modules-digest`, a digest of the steps the job's modules generated, not their
parameters. `cigen hash` mixes it into the hash and warns when the steps it would generate now differ, so a config
generated by another version of cigen never reuses a pass recorded by this one. Editing a file a step reads, such as
`.nvmrc`, changes the hash but not the steps, so it needs no regenerating.

Declare the job's own sources in `inputs` (`src/**`, `tests/**`); the module brings its toolchain's files.

A lockfile can only be hashed when it's there. Without one (a Rust library that doesn't commit `Cargo.lock`, or a
`node` or `ruby` module with `install: false` in a project with no lockfile), the package manager picks the
dependencies' versions when the job runs, the newest the manifest allows. A change to the manifest reruns the job, but
a dependency's new release changes nothing cigen hashes, so a job that passed keeps skipping while the packages it would
now install differ. `cigen validate` names each missing lockfile once, with the jobs whose modules would read it (code
`lockfile_missing`), and `cigen explain` gives the same note beside the lockfile's input line (from 0.3.0).
Commit the lockfile, or rely on a [scheduled run](/docs/skipping/#scheduled-runs), which runs every job. The note
changes no hash and no skip.

## The `rust` module

Installs the Rust toolchain your project pins, adds components and targets, and caches cargo's downloads and `target/`.

| Parameter     | Default                                                             | Meaning                                                                                                                                                                                              |
| ------------- | ------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `toolchain`   | what `rust-toolchain.toml` or `rust-toolchain` names, else `stable` | a channel or version, or `msrv` for `rust-version` in `Cargo.toml` (GitHub); with a toolchain file, this job uses it instead (`RUSTUP_TOOLCHAIN`)                                                    |
| `components`  | `[]`                                                                | components to add, such as `[clippy, rustfmt]`                                                                                                                                                       |
| `targets`     | `[]`                                                                | targets to add, such as `[x86_64-unknown-linux-musl]`                                                                                                                                                |
| `cache`       | `true`                                                              | cache the cargo registry, git dependencies and `target/`                                                                                                                                             |
| `path`        | `.`                                                                 | the workspace root, where `Cargo.toml` and `Cargo.lock` are                                                                                                                                          |
| `save_branch` | the repository's default branch                                     | GitHub: the only branch that saves the cargo cache; other branches restore it. `"*"`: every branch saves (GitHub only)                                                                               |
| `tools`       | `[]`                                                                | GitHub: cargo tools to install with `taiki-e/install-action`, such as `[cargo-hack, cargo-deny@0.18]`; one without an exact version gets the newest release it takes in, which the job's hash covers |

A job's `toolchain:` beside a toolchain file wins for that job: the install step sets
`RUSTUP_TOOLCHAIN`, which rustup reads before the file, so a nightly `cargo fmt` job can sit beside a pinned stable.

It installs with `rustup`, which GitHub's runners and the Rust images ship. On GitHub Actions it caches with
`Swatinem/rust-cache`, pinned to a commit, whose `save-if` is true only on `save_branch`'s own runs; on CircleCI with
`restore_cache` and `save_cache`, keyed by the
architecture, the toolchain and `Cargo.lock`.

`toolchain: msrv` installs the crate's minimum supported Rust version, from `rust-version` in
`Cargo.toml` (the workspace's `[workspace.package]` when the crate inherits it), on GitHub Actions only. cigen reads it
each time it hashes the job and hands it to the install step, so a bump to `rust-version` reruns the job and installs
the new version without a regenerate. A `Cargo.toml` with no `rust-version` is an error that names the file.

`tools:` installs cargo tools with `taiki-e/install-action`, pinned to a commit, on GitHub
Actions only. A tool with an exact version (`cargo-nextest@0.9.100`) is installed as written. Any other tool
(`cargo-hack`, or the line `cargo-deny@0.18`) is resolved when the job is hashed, to the newest stable release it takes
in, from install-action's manifest of the tool or, for a tool it installs with cargo-binstall, the crates.io index. The
job installs that release, and its hash covers it, so a new release reruns the job. cargo-binstall builds a tool from source when
the crate publishes no prebuilt binary for the runner, which makes the job slower; a tool with a manifest downloads
prebuilt on the platforms its manifest lists.

Its full reference is
[`src/modules/rust/README.md`](https://github.com/DocSpring/cigen/blob/main/src/modules/rust/README.md).

## The `node` module

Installs Node and the package manager your project pins (npm, pnpm or Yarn), runs a frozen install, and caches the
package manager's downloads. Node's version comes from `.nvmrc`, `.node-version` or a `nodejs` line in `.tool-versions`, else `engines.node` in `package.json`, and pnpm's or Yarn's from `packageManager` in
`package.json`. Version files may sit side by side when they name the same Node (from 0.3.0); all are hashed, and two
that disagree are an error naming the files. A `version:` parameter beside them must name the same version, a leading
`v` aside. A Yarn 1 project
without `packageManager` (a `# yarn lockfile v1` header in `yarn.lock`) may pin Yarn with an exact `yarn 1.x.y` line in
`.tool-versions` instead: the module installs that release through Corepack and runs
`yarn install --frozen-lockfile`. It refuses what would make Corepack run another release: a `packageManager` in a
`package.json` above the package, a `devEngines.packageManager` that doesn't name the pinned release exactly, or a
`.corepack.env`. For a Yarn project, a `yarn-path` in `.yarnrc` or `yarnPath` in `.yarnrc.yml` must be set in a tracked
file and name a tracked file in the project, links followed, which is hashed. Files above the checkout, which only a
self-hosted runner has, aren't seen. With no pin, it refuses, since the runner's own Yarn could change without the hash
moving:

```json title="package.json"
{
  "private": true,
  "packageManager": "pnpm@9.15.0",
  "scripts": { "lint": "eslint ." }
}
```

```yaml title="pnpm-lock.yaml"
lockfileVersion: '9.0'
```

```text title=".nvmrc"
22
```

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      lint:
        modules: [node]
        inputs: ['src/**']
        steps:
          - run: pnpm lint
```

| Parameter         | Default                                                                                                          | Meaning                                                                                                                   |
| ----------------- | ---------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `version`         | what `.nvmrc` or `.node-version` in `path` or the root says, else `package.json`'s `engines.node`, else an error | a Node version, or `preinstalled` for the Node the image or runner already has                                            |
| `package_manager` | `package.json`'s `packageManager`, else the one lockfile present, else an error                                  | `npm`, `pnpm` or `yarn`                                                                                                   |
| `install`         | `true`                                                                                                           | run a frozen install (`npm ci`, `pnpm install --frozen-lockfile`, `yarn install --immutable`)                             |
| `cache`           | `true`                                                                                                           | cache the package manager's downloads                                                                                     |
| `path`            | `.`                                                                                                              | the directory holding `package.json` and the lockfile                                                                     |
| `save_branch`     | the repository's default branch                                                                                  | GitHub: the only branch that saves the download cache; other branches restore it. `"*"`: every branch saves (GitHub only) |

On GitHub Actions it uses `pnpm/action-setup` for pnpm, Corepack for Yarn, and `actions/setup-node` (pinned to commits).
setup-node's own cache saves on every ref, so it's off, and the module caches the same folder with
`actions/cache/restore` and `actions/cache/save`, keyed as setup-node keyed it (the OS, the architecture, the package
manager and the lockfile), saving only on `save_branch`. On CircleCI, Node comes from the job's
image: a `cimg/node` or `node` image tagged with an exact version the pin takes in (`cimg/node:22.12.0`), or any image
with `version: preinstalled`; pnpm and Yarn come through Corepack, and the cache through `restore_cache` and
`save_cache`. It adds every tracked `package.json` under `path`, and in `path` and each folder above it the lockfiles,
workspace and package manager config, the pnpmfile, Yarn's plugins, releases and cache, patches and the version files,
to the job's inputs, along with files the config names elsewhere (a `pnpmfile`, Yarn's `yarnPath`, plugins,
`cacheFolder` and `patchFolder`), and the files `package.json` and `pnpm-workspace.yaml` point the install at: patches
(pnpm's `patchedDependencies`, Yarn's `patch:`), local `file:` tarballs and directories, a `link:` or `portal:`
package's `package.json`, and Yarn's `exec:` scripts. A path through a symbolic link git tracks
(`link:packages/client-ts`, with `packages/client-ts` a link to `../../packages/client-ts`) is read where the link
leads, and the link counts too, with everything it reaches; a link that leaves the project makes the job run every time.
One of those that git doesn't track makes the job run every time, except a local package in an untracked folder
inside a workspace member, such as another member's build output (`"@x/api": "../../packages/api/dist"`). There every
tracked file of that member is hashed in its place. On GitHub a loose version
(`22`, `lts/*`, an `engines.node` range) is hashed as the newest Node release it takes in, so a new release reruns the
job (see [floating toolchains](/docs/skipping/#floating-toolchains)). Its full reference is
[`src/modules/node/README.md`](https://github.com/DocSpring/cigen/blob/main/src/modules/node/README.md).

## The `apt` module

Installs Linux system packages with `apt-get`. The `.deb` files it downloads are cached, so a job
whose packages are cached doesn't wait on a slow mirror. Off Linux it installs nothing, so a matrix that also runs on
macOS or Windows needs no `if:` around it:

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      desktop:
        image: ${{ matrix.os }}
        github:
          strategy:
            matrix:
              os: [ubuntu-24.04, macos-15, windows-2025]
        modules:
          - apt: { packages: [libwebkit2gtk-4.1-dev, librsvg2-dev, xvfb] }
        inputs: ['src/**']
        steps:
          - run: make build
```

| Parameter     | Default                                                        | Meaning                                                                                                                                                                                        |
| ------------- | -------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `packages`    | required                                                       | the packages to install: Debian package names, each with an optional `=<version>` (`libwebkit2gtk-4.1-dev`, `xvfb=2:21.1.12-1ubuntu1`)                                                         |
| `deb_cache`   | `true`                                                         | keep the packages' `.deb` files in the cache                                                                                                                                                   |
| `save_branch` | the repository's default branch: on CircleCI, `default_branch` | on GitHub, the only branch that saves the `.deb` cache, which other branches restore; on CircleCI, the branch whose cache other branches fall back to. `"*"`: every branch saves (GitHub only) |

A package that isn't a Debian package name, with an optional version, is an error, so shell text in the list never
reaches the install step. The package list, with any pinned versions, goes into the job's hash, so a changed list or
pin reruns the job. A package the mirror moves to a new version doesn't: cigen can't see the mirror's versions when it
plans, the same limit a hand-written `apt-get install` step has. Pin `name=version` when a job's result depends on the
exact version ([#1126](https://github.com/DocSpring/cigen/issues/1126) would resolve versions in the planner). The
`.deb` cache is keyed by the architecture, the OS release and the package list, and kept apart from the `playwright`
module's, so a job can list both. Its full reference is
[`src/modules/apt/README.md`](https://github.com/DocSpring/cigen/blob/main/src/modules/apt/README.md).

## The `playwright` module

Installs Playwright's browsers and, on Linux, the system packages they need. It comes after `node` in the job's
`modules:`, because Playwright runs from the `node_modules` that `node` installs; listed without `node` before it,
generation fails and says so. Here the end-to-end tests are a package of their own:

```json title="e2e/package.json"
{
  "private": true,
  "devDependencies": { "@playwright/test": "1.49.0" }
}
```

```json title="e2e/package-lock.json"
{ "lockfileVersion": 3 }
```

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      e2e:
        image: ubuntu-24.04
        modules:
          - node: { path: e2e }
          - playwright: { path: e2e, browsers: [chromium, firefox] }
        inputs: ['src/**', 'e2e/tests/**']
        steps:
          - run: cd e2e && npx --no -- playwright test
```

| Parameter     | Default                                                        | Meaning                                                                                                                                                                                                      |
| ------------- | -------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `browsers`    | `[chromium]`                                                   | the browsers to install: `chromium`, `chromium-headless-shell`, `firefox`, `webkit`, `chrome` or `msedge`                                                                                                    |
| `system_deps` | `true`                                                         | install the system packages the browsers need (`--with-deps`)                                                                                                                                                |
| `deb_cache`   | `true`                                                         | keep those packages' `.deb` files in the cache (with `system_deps`)                                                                                                                                          |
| `save_branch` | the repository's default branch: on CircleCI, `default_branch` | on GitHub, the only branch that saves the browser and `.deb` caches, which other branches restore; on CircleCI, the branch whose caches other branches fall back to. `"*"`: every branch saves (GitHub only) |
| `path`        | `.`                                                            | the directory whose `package.json` depends on Playwright                                                                                                                                                     |

It reads the installed Playwright's version and caches `~/.cache/ms-playwright` under it and the OS release, saved on
GitHub only from `save_branch`. On macOS, where Playwright keeps its browsers in
`~/Library/Caches/ms-playwright`, it links that directory to the cached one first, and the OS release is macOS's major
and minor version. On Linux, it tells apt to keep the `.deb` files it downloads for `playwright install-deps` in a
cached directory, prunes that directory to the packages installed, and on GitHub saves it only from `save_branch`, under
a key named for the browsers and those packages, so pull requests and other branches read `save_branch`'s packages and
never write a cache of their own. A workspace member takes the package manager from its workspace root. It adds
`package.json`, the lockfile and `playwright.config.*` to the job's inputs. `chrome` and `msedge` install the vendor's
current stable release, and apt's package versions aren't pinned, so neither moves the hash. On CircleCI each branch
saves both caches under its own name (so each new branch stores its own copy of the browsers) and restores its own, then
`save_branch`'s, never another feature branch's. Its full reference is
[`src/modules/playwright/README.md`](https://github.com/DocSpring/cigen/blob/main/src/modules/playwright/README.md).

## The `services` module

> From 0.2.1. In 0.2.0, define services at the top level and name them in each job (see
> [services](/docs/jobs/#services)).

Runs Postgres, Redis or MySQL beside the job as service containers, waits until each is ready, and sets the variables
the job connects with:

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      test:
        modules:
          - services: { postgres: '17', redis: '7.4' }
        inputs: ['src/**']
        steps:
          - run: psql -c 'select 1' && sh tools/ping-redis.sh # psql reads PG*, the script REDIS_URL
```

| Parameter      | Default        | Meaning                                                                                                  |
| -------------- | -------------- | -------------------------------------------------------------------------------------------------------- |
| `postgres`     | none           | a version (the official image's tag), or `{ version \| image, name, env, credentials, port, variables }` |
| `redis`        | none           | a version (the official image's tag), or `{ version \| image, name, env, credentials, port, variables }` |
| `mysql`        | none           | a version (the official image's tag), or `{ version \| image, name, env, credentials, port, variables }` |
| `database_url` | `DATABASE_URL` | the variable the database's URL goes in, or `false` for none                                             |
| `durable`      | `false`        | `true` keeps the servers' crash safety (a disk flush on every commit)                                    |

The job gets `DATABASE_URL` (when there's one database; `database_url: false` sets none, for Rails' parallel tests, and
`database_url: TEST_DATABASE_URL` names another variable), `PGHOST`, `PGPORT`, `PGUSER`, `PGPASSWORD` and `PGDATABASE`
for Postgres, `REDIS_URL` for Redis, and `MYSQL_HOST` and `MYSQL_TCP_PORT` for MySQL, whose `mysql` client logs in from
the `~/.my.cnf` the module writes (it takes no user from the environment). A Postgres password may hold symbols: it's
percent-encoded in `DATABASE_URL` and set as written in `PGPASSWORD`, though not `${{`, `<<` or whitespace beyond
ASCII's. On GitHub Actions each service gets a health check that GitHub waits for, and the host
and port are chosen when the job runs: a service's name in a container job, `127.0.0.1` and the published port on the
runner. On CircleCI each service is a secondary image beside the job's
container `image` (which it needs), and a step waits for its port. For MariaDB, give the `mysql` service its image
(`mysql: { image: 'mariadb:12.3' }`): the health check tries `mariadb-admin` before `mysqladmin`, so MariaDB 11.0 and
later, which have no `mysqladmin`, get healthy. Every job that uses a service lists the module: a job
that names another job's module service in its `services:` fails validation, since its hash wouldn't cover that service.
A step that restarts Docker stops the services for the rest of the job, and nothing starts them again:
`lockyer-labs/github-actions-hacks` does unless `docker: false`, and its `/docker` sub-action always does. `cigen
validate` warns about either in a job with services.
A module's service belongs to its job, so two jobs, or the entries of a `matrix:` with
`postgres: '${{ matrix.postgres }}'`, each run their own version under the same name. A top-level service's name may not
hold an `@`, which cigen keeps for those.

Each server's flush to disk on every commit is off unless `durable: true`: Postgres runs with
`fsync`, `synchronous_commit` and `full_page_writes` off, MySQL with `innodb_flush_log_at_trx_commit = 0` and
`sync_binlog = 0`, and Redis with no snapshots or append-only file. A CI container is thrown away after the job, so only
a crash would lose anything, and every query sees the same data. It drops unused work rather than speeding tests up: on
two measured suites, step time didn't change ([#508](https://github.com/DocSpring/cigen/issues/508)). Both
providers start each server with the settings as its `command`, so InnoDB's doublewrite buffer is off too, and any MySQL
root password works. In 0.4.0, on GitHub, the health check changed the settings at run time once
the server was ready, which left doublewrite on and made a random or hashed root password an error. A job
that tests crash recovery, or a non-official `image` whose entrypoint doesn't pass flags to the server, wants
`durable: true`. Released actionlint doesn't know a service container's `command` yet, so it reports one error per
service: [linting the generated workflows](/docs/providers/#linting-the-generated-workflows) says how to ignore it.

A service given as a mapping also takes `port: default`, which puts it at its own port on a GitHub
runner (`6379:6379`) where Docker would pick a free one, and `variables: false`, which sets none of that service's
variables. Together they suit a suite that connects to `localhost:6379` itself, or that gives each parallel test worker
its own Redis database unless `REDIS_URL` is set: `redis: { version: '7.4', port: default, variables: false }`.

Without `POSTGRES_DB`, `DATABASE_URL` and `PGDATABASE` name the `postgres` database, the server's own, which a task
that drops the database it connects to (Rails' `db:drop`) can't drop: set `env: { POSTGRES_DB: app_test }`. An app
config that passes a password itself (a `password:` in `config/database.yml`) overrides `PGPASSWORD`.

There's no default version. The hash holds the digest a tag such as `postgres:17` points to when the job is hashed
(see [moving image tags](/docs/skipping/#moving-image-tags)), so a new image under the tag reruns the job. A digest
(`postgres: { image: 'postgres:17@sha256:<digest>' }`) is exact and isn't looked up.

An image in a private registry takes `credentials: { username, password }`: GitHub's service
`credentials`, with the password one `${{ }}` expression (`${{ secrets.GITHUB_TOKEN }}`), or CircleCI's `auth`, with the
password an environment variable (`$REGISTRY_PASSWORD`). cigen refuses a password written out, which would be public in
the generated config. Each provider names a secret its own way, so a config that generates for both can't use
`credentials`. The check catches a password written out by accident, not every expression: GitHub's `${{ 'hunter2' }}`
or a `||` fallback passes it. Credentials aren't in the job's hash. The tag lookup uses them, when
the hash step can read the password (see [moving image tags](/docs/skipping/#moving-image-tags)); without a login a
private tag makes the job run every time. Its full reference is
[`src/modules/services/README.md`](https://github.com/DocSpring/cigen/blob/main/src/modules/services/README.md).

## The `kache` module

> From 0.2.1.

Caches the job's Rust compiles with [kache](https://github.com/kunobi-ninja/kache), which wraps `rustc`. List it after
the `rust` module:

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      test:
        modules:
          - rust
          - kache
        inputs: ['src/**']
        steps:
          - run: cargo test
```

| Parameter           | Default                                                        | Meaning                                                                                                                                                                                                                                                                                                                                                          |
| ------------------- | -------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `version`           | the release the module pins (`2.5.0`)                          | a kache release, such as `2.5.0`                                                                                                                                                                                                                                                                                                                                 |
| `save_branch`       | the repository's default branch: on CircleCI, `default_branch` | the only branch that saves the kache store; other branches read it                                                                                                                                                                                                                                                                                               |
| `remote`            | none                                                           | An S3-compatible bucket: `bucket`, and optionally `region` (`us-east-1`), `endpoint` (`https://` only), `prefix` (`artifacts`), and on GitHub `access_key_secret` and `secret_key_secret`, and `write_access_key_secret` and `write_secret_key_secret` for write keys named differently; on GitHub each value may be `${{ vars.NAME }}` or `${{ secrets.NAME }}` |
| `write_environment` | `kache-write`, with `remote`                                   | GitHub: the environment holding the bucket's write keys; `null` names none                                                                                                                                                                                                                                                                                       |
| `manifest_key`      | none                                                           | GitHub, with `remote`: kache-action's `manifest-key`, which also turns on its sharded prefetch and upload                                                                                                                                                                                                                                                        |

On GitHub Actions it uses `kunobi-ninja/kache-action`, pinned to a commit, with the store in the Actions cache. It saves
only on a `push`, `workflow_dispatch` or `schedule` run of `save_branch`, or the `closed` run of a
pull request merged into it, never on an open pull request, a merge group, `pull_request_target`, `issue_comment` or
`workflow_run`. On CircleCI it restores `save_branch`'s store with `restore_cache`, installs the release after checking
it against a checksum the module pins, and saves the store after the job's steps; other branches save an empty one, so
nothing their generated config compiled reaches `save_branch`. A branch that changes its own config can still write
under `save_branch`'s key
([known problem 28](https://github.com/DocSpring/cigen/blob/main/internal_docs/STATUS.md#known-problems)). Each job
keeps a store of its own.
A setup that fails leaves Cargo compiling without kache, so the job is slower but still passes or fails on its own.

With `remote`, kache also shares compiles through an S3-compatible bucket (S3, R2, MinIO). The
keys come from secrets, never config: `KACHE_S3_ACCESS_KEY` and `KACHE_S3_SECRET_KEY`, or on GitHub the names in
`access_key_secret` and `secret_key_secret`, and for write keys named differently, `write_access_key_secret` and
`write_secret_key_secret`. Only `save_branch` writes:

- On GitHub, keep read-only keys in repository secrets, and write keys under the same names in a `kache-write`
  environment whose deployment branches are `save_branch`. The job names the environment only on a push to
  `save_branch` (with `deployment: false`, so no deployments), so no pull request, schedule, `pull_request_target` or
  `workflow_run` gets the write keys. kache writes only on a protected branch's push, so protect `save_branch`. With a
  remote, the module turns kache-action's Actions cache off, so a fork's pull request, which gets no keys (and no
  bucket, if a secret names it), compiles cold.
- On GitHub, with `write_access_key_secret` and `write_secret_key_secret` (set both), each key is one expression,
  `${{ secrets.<write name> || secrets.<read name> }}`: only the job that names the write environment has the write
  secret, so every other run gets the read-only key. Store those secrets **only** in the write environment, never as
  repository secrets, or every ref gets write access. They need a `write_environment`, and CircleCI refuses them.
- On GitHub, `bucket`, `region`, `endpoint` and `prefix` may each be exactly `${{ vars.NAME }}` or
  `${{ secrets.NAME }}`, for a repository that keeps them in its settings. `manifest_key` sets kache-action's
  `manifest-key`; give each kind of build its own (clippy, test, release).
- On CircleCI, the job writes the remote to a kache config file, read-only on every branch but `save_branch`. The keys
  a job gets are every branch's keys: cigen attaches a job's contexts to every run, and a context restricted to one
  branch fails the others' workflows. A branch that edits its own config can drop the read-only setting (known
  problem 28), so give CircleCI read-only keys if only `save_branch` may write.

Either way, the bucket's policy is the real boundary: only the write keys get `s3:PutObject`.

```yaml
# fragment
modules:
  - rust
  - kache:
      remote:
        bucket: build-cache
        region: auto
        endpoint: https://<account>.r2.cloudflarestorage.com
```

The store never decides a skip: `cigen hash` runs before kache is installed, and the store isn't an input. Every
`.kache.toml` is, and so are the version and the remote, so changing them reruns the jobs that use it. A value from a
variable is hashed as written, so changing the variable reruns nothing; that's safe, since the store never decides a
skip. Other remote
stores (GCS, OCI) and Windows runners aren't supported yet. Its full reference is
[`src/modules/kache/README.md`](https://github.com/DocSpring/cigen/blob/main/src/modules/kache/README.md).

## The `ruby` module

> From 0.2.1.

Installs Ruby, runs `bundle install` with the lockfile frozen, and caches the installed gems. For a project with these
files:

```ruby title="Gemfile"
source 'https://rubygems.org'
gem 'rspec'
```

```text title="Gemfile.lock"
GEM
  remote: https://rubygems.org/
  specs:
    rspec (3.13.0)

DEPENDENCIES
  rspec
```

```text title=".ruby-version"
3.4.1
```

a job lists it in `modules:`:

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      test:
        modules: [ruby]
        inputs: ['lib/**', 'spec/**']
        steps:
          - run: bundle exec rspec
```

| Parameter     | Default                                                                                               | Meaning                                                                                                                                                                                          |
| ------------- | ----------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `version`     | what `.ruby-version` or `.tool-versions` in `path` or the nearest folder above it says, else an error | a Ruby version (`3.4.1`, `3.4`, `jruby-9.4`), or `preinstalled` for the Ruby the image or runner already has; version files beside it must name the same version                                 |
| `install`     | `true`                                                                                                | run `bundle install` with the lockfile frozen                                                                                                                                                    |
| `cache`       | `true`                                                                                                | cache the installed gems                                                                                                                                                                         |
| `without`     | `[]`                                                                                                  | Bundler groups to leave out (`BUNDLE_WITHOUT`), such as `[development]`                                                                                                                          |
| `with`        | `[]`                                                                                                  | optional Bundler groups to install too (`BUNDLE_WITH`), such as `[pam_authentication]`                                                                                                           |
| `only`        | `[]`                                                                                                  | install only these Bundler groups (`BUNDLE_ONLY`), such as `[default, test]`; not with `with` or `without`                                                                                       |
| `path`        | `.`                                                                                                   | the directory holding the `Gemfile`                                                                                                                                                              |
| `save_branch` | the repository's default branch: on CircleCI, `default_branch`                                        | on GitHub, the only branch that saves the gem cache, which other branches restore; on CircleCI, the only branch whose saved gems other branches restore. `"*"`: every branch saves (GitHub only) |

Ruby's version comes from `.ruby-version` or a `ruby` line in `.tool-versions` beside the `Gemfile`, else in the nearest
folder above it. A project may hold both files when they name the same Ruby, as rbenv reads one
and asdf or mise the other; both are hashed, and two that disagree are an error naming both. `version:` may sit beside
them when they all name the same version, a `ruby-` prefix aside; every file is hashed, and a mismatch is an error
naming each value.

The gems go to `vendor/bundle`, cached under a key that names the Ruby that runs, the OS release, the Bundler groups and
the lockfile, so gems built for one Ruby never load in another, and gems installed for one set of groups never restore
into a job that installs another. The groups are `without`, `with` and `only`, else the `BUNDLE_WITHOUT`, `BUNDLE_WITH`
or `BUNDLE_ONLY` the job sets in its own `env:`, and Bundler's local config (`.bundle/config` in `path`), which Bundler
reads before the environment. `only` can't be combined with `with` or `without`. They're saved right
after the install, before the job's own steps run.

On GitHub Actions it uses `ruby/setup-ruby`, pinned to a commit, and caches with `actions/cache`, saving only on
`save_branch`, and only on a `push`, `workflow_dispatch` or `schedule` run, or a merged pull
request's `closed` run: `pull_request_target`, `issue_comment` and `workflow_run` can build a pull request's code in the
default branch's cache scope. A version without a patch (`3.4`) resolves from the version list in the commit the module
pins, which is in the job's hash, so it resolves the same way on every run on GitHub-hosted runners. When the version
file is beside the `Gemfile`, setup-ruby reads it itself, so the job installs what it says even before you regenerate
the workflow (`cigen hash` warns until you do).

On CircleCI, Ruby comes from the job's image: a `cimg/ruby` or `ruby` image whose tag is an exact version within the pin
(`cimg/ruby:3.4.1` for `3.4`), or `version: preinstalled`. A tag like `cimg/ruby:3.4` is refused: it moves to each new
patch release under the same text, and cigen would skip the job on a Ruby it never ran on. With `version: preinstalled`
only the image's name is hashed, so pin that image by an exact tag or a digest too. CircleCI's cache is shared by
every branch, so each branch saves its gems under its own name, and `save_branch` never restores another branch's.
The file the cache key reads is under `/tmp/cigen/ruby`, out of the checkout, so a step that
checks for untracked files doesn't find it.

A nightly build (`head`, `ruby-head`) and `system` are refused, since they change under the same name. `Gemfile`, the
lockfile, `.bundle/config`, the gemspecs (path gems' included) and the version files in `path` and above it are inputs;
the installed gems never are. Its full reference is
[`src/modules/ruby/README.md`](https://github.com/DocSpring/cigen/blob/main/src/modules/ruby/README.md).

## The `python` module

Installs Python at the version the project pins, installs its dependencies with uv (`uv sync --locked`) or pip
(`pip install -r`), and caches the package manager's downloads. GitHub Actions only, for now. For a project with these
files:

```toml title="pyproject.toml"
[project]
name = "app"
version = "0.1.0"
requires-python = ">=3.12"
dependencies = ["requests"]

[dependency-groups]
test = ["pytest"]
```

```text title=".python-version"
3.12
```

```toml title="uv.lock"
version = 1
requires-python = ">=3.12"
```

(the lockfile `uv lock` writes, shortened here), a job lists it in `modules:`:

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      test:
        modules:
          - python: { groups: [test] }
        inputs: ['src/**', 'tests/**']
        steps:
          - run: uv run pytest
```

| Parameter         | Default                                                                                                                         | Meaning                                                                                                |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| `version`         | what `.python-version` in `path` or the nearest folder above it says, else `requires-python` in `pyproject.toml`, else an error | a Python version (`3.12`, `3.12.8`) or a PEP 440 specifier (`>=3.12`)                                  |
| `package_manager` | `uv` with a `uv.lock` in `path`, else `pip` with a `requirements.txt` or with `install: false`                                  | `uv` or `pip`                                                                                          |
| `uv_version`      | `required-version` in the nearest `uv.toml` or `[tool.uv]`, else `latest`                                                       | the uv version (`0.13.13`, `0.13.x`, `>=0.13`, `latest`)                                               |
| `install`         | `true`                                                                                                                          | install the dependencies                                                                               |
| `groups`          | `[]`                                                                                                                            | with uv, dependency groups to install too (`--group`), such as `[test]`                                |
| `extras`          | `[]`                                                                                                                            | with uv, optional dependencies to install too (`--extra`)                                              |
| `all_packages`    | `false`                                                                                                                         | with uv, install every member of the uv workspace (`--all-packages`)                                   |
| `all_extras`      | `false`                                                                                                                         | with uv, install every optional dependency (`--all-extras`); not with `extras`                         |
| `only_groups`     | `[]`                                                                                                                            | with uv, install only these dependency groups, without the project (`--only-group`); not with `groups` |
| `requirements`    | `[requirements.txt]`                                                                                                            | with pip, the requirements files to install, relative to `path`                                        |
| `cache`           | `install`'s value                                                                                                               | cache the package manager's downloads                                                                  |
| `path`            | `.`                                                                                                                             | the directory holding `pyproject.toml` or the requirements files                                       |
| `save_branch`     | the repository's default branch                                                                                                 | the only branch that saves the download cache; other branches restore it. `"*"`: every branch saves    |

`install: false` installs Python alone, for a job that runs its own installs. It needs no
`uv.lock` or `requirements.txt` and caches nothing.

It uses `actions/setup-python` and, with uv, `astral-sh/setup-uv`, both pinned to commits. A loose version (`3.12`,
`>=3.12`, a uv `0.13.x`) is hashed as the newest stable release it takes in, and the job installs that release, so a new
release reruns the job (see [floating toolchains](/docs/skipping/#floating-toolchains)). The download cache
(`UV_CACHE_DIR` or `PIP_CACHE_DIR`) is keyed by the OS, the architecture, the package manager, the Python that runs and
the lockfile, and saved right after the install, only on a `push`, `workflow_dispatch` or `schedule` run of
`save_branch`, or the `closed` run of a pull request merged into it, as the `ruby` module's is; setup-python's and
setup-uv's own caches stay off.

uv installs exactly what `uv.lock` says. pip installs what a loose requirement resolves to on the day, so with pip every
requirement must be pinned with `==`: a loose one, a URL, a local path or `-e` makes the job run every time, and
`cigen explain` names the line. Pinned means the complete set, as `pip-compile` or `uv pip compile` write it: the module
installs with `--no-deps` and then runs `pip check`, which fails the job when a dependency isn't pinned. `pip check`
doesn't see an extra's dependencies (`requests[socks]` without `PySocks` passes), so list them too, as `pip-compile`
does. Build
backends (`hatchling`, `setuptools`) aren't pinned by either manager, so a new release of one doesn't rerun the job.
`pyproject.toml`, `uv.lock`, `uv.toml`, `setup.cfg`, `setup.py`, `requirements*.txt` and
`.python-version` in `path` and each folder above it are inputs, with the files a requirements file includes and the
metadata of `uv.lock`'s path dependencies, each workspace member's included. A version with no stable release yet
(`3.15`) installs its newest prerelease. A free-threaded build (`3.14t`) and PyPy (`pypy3.11`) float on their own
releases, PyPy's from PyPy's release list. In a `matrix:` job, `version: '${{ matrix.python }}'` gives each instance its
own Python.
Its full reference is
[`src/modules/python/README.md`](https://github.com/DocSpring/cigen/blob/main/src/modules/python/README.md).

## The `deno` module

Installs Deno at the version the project pins, with `denoland/setup-deno`, and caches `DENO_DIR` (unreleased, on main).
It works on GitHub Actions, on Linux, macOS and Windows runners alike:

```text title=".dvmrc"
2.x
```

```json title="deno.json"
{ "tasks": { "check": "deno check main.ts" } }
```

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      check:
        image: ubuntu-latest
        modules: [deno]
        inputs: ['src/**']
        steps:
          - run: deno task check
```

| Parameter | Default                                                                                                     | Meaning                                                                                                                                                           |
| --------- | ----------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `version` | what `.dvmrc` in `path` or the nearest folder above it says, else the `deno` line of `.tool-versions` there | a Deno release (`2.1.4`) or a line (`2`, `2.x`, `2.1`, `2.1.x`), maybe with a leading `v`                                                                         |
| `cache`   | `true`                                                                                                      | cache `DENO_DIR`, the modules and packages Deno downloads, keyed by `deno.lock` (else `deno.json` or `deno.jsonc`) in `path`; with none of them, there's no cache |
| `path`    | `.`                                                                                                         | the directory holding `deno.json` or `deno.lock`                                                                                                                  |

With no pin, generation fails: the module never picks a Deno for the project. `deno.json`'s `version` field is the
package's own version, so the module doesn't read it. A line resolves to the newest stable release it takes in, from
Deno's release list, the one setup-deno installs from, so a new Deno release the line takes in reruns the job. An exact
pin resolves to itself. A channel (`canary`, `rc`, `lts`, `latest`), a commit and a range with operators (`^2.1`) are
refused, since each moves without any file changing. If the list can't be fetched, or lists no stable release the line
takes in, the job runs: an older release is never taken instead. The pin's file, `deno.lock`, `deno.json` and
`deno.jsonc` are inputs of the job. On CircleCI, generation fails. Its full reference is
[`src/modules/deno/README.md`](https://github.com/DocSpring/cigen/blob/main/src/modules/deno/README.md).

## The `go` module

Installs Go at the version the project pins, downloads its modules (`go mod download`), and caches the module and build
caches. GitHub Actions only, for now. For a module with this `go.mod`:

```text title="go.mod"
module example.com/app

go 1.23
```

a job lists it in `modules:`:

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      test:
        modules:
          - go
        inputs: ['**/*.go']
        steps:
          - run: go test ./...
```

| Parameter    | Default                                                                                                                                  | Meaning                                                                                                      |
| ------------ | ---------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ |
| `version`    | what `.go-version` in `path` or the nearest folder above it says, else the `toolchain` line of `go.work` or `go.mod`, else its `go` line | a Go release (`1.23.4`) or a line (`1.23`, `1.23.x`)                                                         |
| `install`    | `true`                                                                                                                                   | download the modules (`go mod download`)                                                                     |
| `cache`      | `true`                                                                                                                                   | cache the module cache (`GOMODCACHE`) and the build cache (`GOCACHE`)                                        |
| `test_cache` | `false`                                                                                                                                  | replay `go test` results the restored build cache holds (`ok (cached)`), rather than running the tests again |
| `path`       | `.`                                                                                                                                      | the directory holding `go.mod`                                                                               |

It uses `actions/setup-go`, pinned to a commit. The version comes from `version:`, else `.go-version`, else the
`toolchain` line, else the `go` line, of `go.work` when the go command finds one from `path`, otherwise of `go.mod`.
`.go-version` wins because it names the Go to build with, while the `go` line names the oldest Go that may build the
module. setup-go installs the release cigen resolved and sets `GOTOOLCHAIN=local`, so a version older than the `go`
line would fail every build: cigen refuses it when it loads the job. setup-go reads a `.go-version` it's given whole,
so it gets the file only when the file holds the version alone, and the version cigen read otherwise.
A line (`go 1.23`, `1.23.x`) is hashed as the newest stable release it takes in, from Go's
release list at `go.dev/dl`, and the job installs that release, so a new release reruns the job (see
[floating toolchains](/docs/skipping/#floating-toolchains)). A release (`go 1.23.4`, `toolchain go1.23.4`) doesn't
float, and prereleases are refused for now.

`GOMODCACHE` and `GOCACHE` are cached together, keyed by the OS, the architecture, the Go that runs and the `go.sum`
files, with setup-go's own cache off. The build cache only fills while the job's own steps build and test, so the
module saves after them, when the restore missed and the steps passed, and only under a trigger that runs its own ref's
code. Before the job's steps, the module expires the `go test` results the cache holds (`go clean -testcache`): the
restored cache's, or with `cache: false` Go's default one, which a self-hosted runner keeps from job to job. So a test
whose outcome hangs on something the go command doesn't track (a service, a tool on `PATH`, a file a subprocess
reads) runs again whenever the job does; `test_cache: true` replays them.

`go.mod`, `go.sum` and `vendor/modules.txt` in `path`, and `go.work`, `go.work.sum` and `.go-version` in `path` and each
folder above it, are inputs, with the `go.mod` and `go.sum` of each module `go.work` uses and each local `replace`
target, and any symbolic link on the way to one. `GOWORK: ${{ github.workspace }}/<path>` in the job's `env:`, or in the
`env:` of a `github:` block (the job's, its workflow's or the top-level one), names the workspace file instead, and
`GOWORK: off` turns workspace mode off. `GOWORK` set any other way, to `off` or `auto` too (in one step's `env:` unless
it repeats that value, for one command, with `export`, through `$GITHUB_ENV`) or in a job without the module, `GOENV` or
`-modfile=` in `GOFLAGS` naming a file in the checkout, and `-modfile` on the go command line make the job run every
time. `path` must be the module's folder, not a symbolic link to it. The packages' own files aren't inputs: `**/*.go`
covers the Go sources, and a project with `testdata/` folders, `//go:embed` files, or assembly (`.s`) and cgo (`.c`,
`.h`) sources declares those in `inputs` too. A cgo build also uses the runner image's C compiler and libraries, which
aren't hashed. Its full reference is
[`src/modules/go/README.md`](https://github.com/DocSpring/cigen/blob/main/src/modules/go/README.md).

## The `java` module

Installs a JDK and caches Maven's downloads, leaving the project's own artifacts out of the cache. Maven only, for now.
For a project with these files:

```xml title="pom.xml"
<project>
  <modelVersion>4.0.0</modelVersion>
  <groupId>org.example</groupId>
  <artifactId>app</artifactId>
  <version>1.0-SNAPSHOT</version>
</project>
```

```text title=".java-version"
21
```

a job lists it in `modules:`:

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      test:
        modules: [java]
        inputs: ['src/**']
        steps:
          - run: mvn --batch-mode verify
```

| Parameter        | Default                                                                                                            | Meaning                                                                                                                          |
| ---------------- | ------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------- |
| `version`        | what `.java-version`, `.tool-versions` or `.sdkmanrc` in `path` or the nearest folder above it says, else an error | a feature release (`21`), a line (`21.0`, `21.0.5`) or a release with its build (`21.0.5+11`)                                    |
| `distribution`   | the one the version file names (`java=21-tem`, `java temurin-21`), else `temurin`                                  | the JDK distribution setup-java installs; cigen resolves loose versions for `temurin` only                                       |
| `cache`          | `true`                                                                                                             | cache Maven's local repository, the wrapper's Maven and, on GitHub, the JDK                                                      |
| `exclude_groups` | `[]`                                                                                                               | more groupIds to leave out of the cached repository                                                                              |
| `path`           | `.`                                                                                                                | the directory holding the root `pom.xml`                                                                                         |
| `save_branch`    | the repository's default branch: on CircleCI, `default_branch`                                                     | the only branch that saves the caches (on CircleCI, whose saves other branches restore). `"*"`: every branch saves (GitHub only) |

On GitHub it uses `actions/setup-java`, pinned to a commit. A loose Temurin version (`21`) is hashed as the newest GA
release it takes in, from the Adoptium API, and the job installs that release, so a new release reruns the job (see
[floating toolchains](/docs/skipping/#floating-toolchains)). Another distribution needs at least `major.minor.patch`.
Version files that disagree are an error that names each file. On CircleCI the job's image provides the JDK.

Maven's local repository (`~/.m2/repository`) is keyed by the OS, the architecture and every `pom.xml`, the wrapper's
settings and `.mvn/extensions.xml`, the files setup-java keys Maven on, plus parent poms and `.mvn/extensions.xml` above
`path`. It's saved after the job's steps, since Maven downloads while they run, and only where `save_branch` allows. The
project's own artifacts are removed from it after the restore and before the save, so a SNAPSHOT of a sibling module
from an earlier commit never stands in for the one the commit builds. cigen reads each pom's `groupId:artifactId` from
the root pom and every module it lists, and removes only those, never a whole group. A module without a `<groupId>`
takes its parent's. A groupId or artifactId written with a property is read when the pom or a parent pom in the project
defines it in `<properties>`. One defined nowhere in the project, or a module path built from a property, is an error,
since a wrong guess would make a build wrong. `exclude_groups` leaves out whole groups the poms don't name. Every
SNAPSHOT and Maven's download markers are removed too: Maven checks a SNAPSHOT only once a day, so a restored one would
stand in for the newer one a fresh runner downloads. The clean-up lists one folder per pom. On a GitHub runner, outside
a container, the module's steps run through two local actions that `cigen generate` writes,
`.github/cigen/java-restore` and `.github/cigen/java-save`, so a job carries two steps rather than eight. The clean-up
runs from one generated script, `.github/cigen/steps/java-clean-<digest>.sh`, named by the digest of what it runs: a
new module makes a new script, and the job reruns. The actions' digest is in every job's hash, so a cigen release that
changes them reruns the jobs that use them. Windows runs them too, in Git Bash. The job checks the SHA-256 of each of
these files right after its checkout ([Skipping](/docs/skipping/#installing-cigen-on-the-runner)), so one edited by hand
fails the job before it runs. A container job, whose image may have no bash, carries the steps inline, and runs the
clean-up from the script once the list is longer than the script's two lines (about a dozen modules). A job whose
`checkout:` may leave cigen's files out carries everything inline. The wrapper's Maven (`~/.m2/wrapper/dists`) has a cache of its own, keyed by
`.mvn/wrapper/maven-wrapper.properties`. On GitHub the module's first step says whether the run saves (`save_branch`,
under a trigger that runs its own ref's code), and every save reads that step's output, so a job carries the condition
once. Each save takes its key from its restore.

Every `pom.xml` under `path`, the parent poms above it, `.mvn/**` in `path` and each folder above it, a settings file
`.mvn/maven.config` names, `mvnw`, `mvnw.cmd` and the version files are inputs, so a changed pom reruns the job. Its
full reference is
[`src/modules/java/README.md`](https://github.com/DocSpring/cigen/blob/main/src/modules/java/README.md).

## More modules

An S3-compatible store comes next. The
[module catalogue](https://github.com/DocSpring/cigen/blob/main/src/modules/README.md) lists the ones that exist.
