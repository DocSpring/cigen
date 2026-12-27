---
title: Vector
description: Vector's pull request tests ported to cigen as one 222-line file, in place of two workflows, a composite action and ten path filters. Over 100 commits it skipped as much as Vector's hand-written filters, and it ran a docs check those filters missed.
project: vectordotdev/vector
repository: https://github.com/vectordotdev/vector
commit: a95afb8c281820c77e3fb974d17041442ac321dd
studied: 2026-12-26
draft: true
---

Vector is an observability data pipeline written in Rust. One repository holds the `vector` binary, 28 library
crates under `lib/`, the `vdev` developer tool, the VRL playground and the website. Its pull request tests are 17 job
runs: rustfmt and prettier, clippy, the unit tests, four TLS provider builds, the VRL tests and playground, and checks
for licenses, events, docs, Markdown, shell scripts and GitHub Actions workflows.

We ported those jobs to one cigen config, without changing Vector, and replayed 100 commits of its history with a cigen
built from main. What we found:

- **One file in place of four.** Vector's jobs live in `test.yml` and `unit-tests.yml`. They share a 283-line
  composite action, and ten path filters in `changes.yml` decide which of them run. The port is one 222-line file.
- **No hand-pinned actions.** Vector's jobs name five third-party actions 19 times, each pinned to a commit by hand
  with its tag in a comment. The port names none: cigen's `rust` module brings the setup
  steps, and cigen pins each action it generates to a commit.
- **The same amount of skipping.** Over the 100 commits, the port used 5,328 job-minutes and Vector's filters 5,322,
  out of 7,320 if every job ran on every commit.
- **A dependency the filters miss.** Vector's filter skipped a docs check on three commits that moved VRL, whose
  docs the check builds from `Cargo.lock`. cigen hashes `Cargo.lock` for every job whose steps run Rust tools. The
  check ran on all three.

In the config below, every job cigen skipped where Vector's filter would have run it changed no file the job reads.

## How Vector decides what runs

`test.yml` starts with a `changes` job, which calls `changes.yml`. That workflow runs `dorny/paths-filter` with 24
named filters, and each job in `test.yml` has an `if:` that names the filters it depends on. The ten filters these
jobs use are 95 lines. For example, the Rust jobs run when the `source` filter matches (`src/**`, `lib/**`,
`Cargo.lock`, `rust-toolchain.toml`, `scripts/**` and nine more paths) or when a CI file changes.

The filters are written by hand, and some of them name less than the job reads:

- **The docs check misses VRL bumps.** `check-docs` runs `make check-docs`, which builds the VRL function docs with
  `vdev build vrl-docs`. That command takes the VRL commit from `Cargo.lock`. The job's `cue` filter lists
  `website/cue/**` and `vdev/Cargo.toml` but not `Cargo.lock`. Three of the 100 commits moved VRL to a new commit
  (`ff379ef84`, `fdcdeb8dc` and `7de433c19`), and Vector's filter skipped the docs check on all three. In the port
  the job runs `rustup`, so cigen hashes `Cargo.lock` for it without being told, and the job ran on all three.
- **The formatting check misses files its style check reads.** `make check-fmt` runs rustfmt, then prettier on YAML, JSON,
  JavaScript and TypeScript, then a style check (a final newline, no CRLF, no trailing spaces) on every tracked file
  except images and a few binary formats. Its filters cover the Rust sources and prettier's file types. Vector's filter
  skipped the check on 10 of the 100 commits, and each of them changed files the style check reads, such as Markdown
  and CSS. cigen can't see inside `vdev`, so we found this by reading its source. The port's `check-fmt` lists every
  file the check reads, and it ran on all 100.
- **The scripts check misses the tool it runs.** `make check-scripts` installs `vdev` at the version in
  `vdev/Cargo.toml` and runs shellcheck through it. Its filter lists `**/**.sh` and `changes.yml` only.

A filter can also name more than a job reads. `check-package-repositories` builds `vdev` and runs its `--help`, but its
filter includes `scripts/environment/prepare.sh`, which the job never runs. The port lists what the build reads, and
the job ran on 32 commits where Vector's filter ran it on 36.

## The same CI with cigen

The port is one file. A `rust` template holds what the Rust jobs share (the environment and the inputs), and the
`rust` module installs the toolchain `rust-toolchain.toml` pins and caches `target/`. Vector's composite action runs
`scripts/environment/prepare.sh` with a list of tools, and the port calls the same script from a `prepare` command.

```yaml
# .cigen/config.yml
# vector's pull request test suite (test.yml and unit-tests.yml) as one cigen workflow.
provider: github

templates:
  # test.yml's workflow env, for every job.
  suite:
    env:
      CONTAINER_TOOL: docker
      DD_ENV: ci
      VECTOR_LOG: vector=debug
      VERBOSE: 'true'
      CI: 'true'
      PROFILE: debug
  rust:
    env:
      RUST_BACKTRACE: full
      CARGO_TERM_COLOR: always
      CARGO_INCREMENTAL: '0'
    inputs:
      - '*.rs'
      - Cargo.toml
      - /Cargo.lock
      - /.cargo
      - /build.rs
      - /proto
      - /lib
      - /src
      - /benches
      - /tests
      - /Makefile
      - /scripts/environment

commands:
  # The tools the setup action's prepare.sh installs, by its module names.
  prepare:
    parameters:
      tools: { type: string }
    steps:
      - name: Install tools
        # refused: prepare.sh writes $GITHUB_PATH and $GITHUB_ENV (it is the tool installer)
        trust_inputs: installs pinned tools from scripts/environment, which every job's inputs hold
        env:
          GITHUB_TOKEN: ${{ github.token }}
        run: ./scripts/environment/prepare.sh --modules=<< parameters.tools >>

workflows:
  ci:
    skip: planner
    runs_on: ubuntu-24.04
    github:
      on:
        pull_request: {}
        merge_group: { types: [checks_requested] }
      permissions: { contents: read }
      concurrency:
        group: ${{ github.workflow }}-${{ github.ref }}
        cancel-in-progress: true
    jobs:
      check-fmt:
        extends: [suite, rust]
        modules: [rust]
        # vdev check fmt runs rustfmt, prettier on YAML, JSON, JS and TS, and a style check (final newline,
        # CRLF, trailing spaces) on every tracked file but images and a few binary formats
        inputs:
          include: ['**']
          exclude:
            [
              '*.png',
              '*.svg',
              '*.gif',
              '*.ico',
              '*.html',
              '*.desc',
              '*.avsc',
              '*.avro',
              '*.pb',
            ]
        steps:
          - modules: all
          - prepare: { tools: prettier }
          - run: make check-fmt

      check-actionlint:
        extends: suite
        inputs:
          [
            /.github/workflows,
            /.github/actions,
            /.github/actionlint.yaml,
            /Makefile,
            /scripts/environment,
          ]
        toolchains: [node] # actionlint from scripts/environment/npm-tools
        steps:
          - prepare: { tools: actionlint }
          - run: make check-actionlint

      check-clippy:
        extends: [suite, rust]
        modules: [rust]
        steps:
          - modules: all
          - prepare: { tools: 'protoc,libsasl2' }
          - run: make check-clippy

      check-package-repositories:
        extends: suite
        modules: [rust]
        env:
          {
            RUST_BACKTRACE: full,
            CARGO_TERM_COLOR: always,
            CARGO_INCREMENTAL: '0',
          }
        # builds only vdev, which has no path dependencies: the workspace's manifests and lockfile, and vdev
        inputs: [Cargo.toml, /Cargo.lock, /.cargo, /vdev]
        toolchains: [rust]
        github:
          timeout-minutes: 45
        steps:
          - modules: all
          - # refused: target/debug/vdev is untracked
            trust_inputs: runs the vdev this step builds from /vdev
            run: |
              cargo build --locked --package vdev
              target/debug/vdev release --help
              if target/debug/vdev release repositories --help; then
                echo 'Package repository commands must be disabled by default.' >&2
                exit 1
              fi
              cargo build --locked --package vdev --features package-repositories
              target/debug/vdev release repositories --help

      test:
        extends: [suite, rust]
        modules: [rust]
        image: ubuntu-24.04-8core
        runner_platform: linux-x64 # a larger runner's own label names no architecture
        github:
          permissions: { contents: read, id-token: write }
        steps:
          - modules: all
          - prepare: { tools: 'cargo-nextest,protoc,libsasl2' }
          - run: make test FEATURES="default,component-validation-tests"

      test-tls-providers:
        extends: [suite, rust]
        modules: [rust]
        matrix:
          name: [none, ring, aws-lc, ring-and-aws-lc]
        env:
          FEATURES: ${{ matrix.name == 'ring' && 'tls-ring' || matrix.name == 'aws-lc' && 'tls-aws-lc' || matrix.name == 'ring-and-aws-lc' && 'tls-ring,tls-aws-lc' || '' }}
        steps:
          - modules: all
          - prepare: { tools: protoc }
          - name: Run provider tests
            run: cargo test --locked -p vector-core --no-default-features --features "${FEATURES}" --lib tls::tests
          - name: Check that Ring is absent
            # refused: a here-string
            trust_inputs: greps cargo tree's output
            if: ${{ matrix.name == 'aws-lc' }}
            run: |
              tree="$(cargo tree --locked -p vector-core --no-default-features --features "${FEATURES}" -e normal --target all --prefix none)"
              if grep -E '^ring v' <<<"${tree}"; then
                echo "Ring is in the normal dependency tree" >&2
                exit 1
              fi

      check-scripts:
        extends: suite
        inputs:
          [/scripts, '*.sh', /Makefile, /vdev/Cargo.toml, /rust-toolchain.toml]
        toolchains: none # rustup installs vdev (cargo binstall), which runs shellcheck: no crate is built
        steps:
          - prepare: { tools: 'rustup,vdev' }
          - run: make check-scripts

      check-events:
        extends: suite
        inputs: [/src, /lib, /Makefile, /vdev/Cargo.toml, /scripts/environment]
        toolchains: [rust] # vdev, installed with cargo binstall, reads the source
        steps:
          - prepare: { tools: 'rustup,vdev' }
          - run: make check-events

      check-licenses:
        extends: suite
        inputs:
          [
            Cargo.toml,
            /LICENSE-3rdparty.csv,
            /license-tool.toml,
            /Makefile,
            /vdev/Cargo.toml,
            /scripts/environment,
          ]
        toolchains: [rust] # dd-rust-license-tool reads Cargo.lock
        steps:
          - prepare: { tools: 'rustup,vdev,dd-rust-license-tool' }
          - run: make check-licenses

      check-docs:
        extends: suite
        inputs:
          [
            /website/cue,
            /website/Makefile,
            /docs/generated,
            /Makefile,
            /vdev/Cargo.toml,
            /scripts/environment,
          ]
        toolchains: [rust] # vdev takes the VRL version from Cargo.lock
        steps:
          - prepare: { tools: 'rustup,vdev,cue' }
          - run: make check-docs
            # refused: the Makefile runs $(VDEV), which prepare.sh exports
            trust_inputs: VDEV is the vdev that prepare.sh installs at its pinned version
          - name: Check Cue website build
            run: cd website && make cue-build

      check-markdown:
        extends: suite
        inputs:
          [
            '*.md',
            /.markdownlint*,
            /Makefile,
            /vdev/Cargo.toml,
            /scripts/environment,
            /rust-toolchain.toml,
          ]
        toolchains: none # rustup installs vdev, which runs markdownlint-cli2 from scripts/environment/npm-tools
        steps:
          - prepare: { tools: 'rustup,markdownlint-cli2' }
          - run: make check-markdown

      check-generated-docs:
        extends: [suite, rust]
        modules: [rust]
        image: ubuntu-24.04-8core
        runner_platform: linux-x64 # a larger runner's own label names no architecture
        # make generate-docs runs website/Makefile's targets and writes into docs/generated and website/generated
        inputs:
          [
            /website/cue,
            /website/Makefile,
            /website/generated,
            /docs/generated,
            /vdev,
          ]
        steps:
          - modules: all
          - prepare: { tools: 'protoc,cue,prettier,libsasl2' }
          - run: make check-generated-docs

      test-vrl:
        extends: [suite, rust]
        modules: [rust]
        image: ubuntu-24.04-8core
        runner_platform: linux-x64 # a larger runner's own label names no architecture
        inputs: [/website/cue]
        steps:
          - modules: all
          - prepare: { tools: 'protoc,wasm-pack' }
          - run: make test-vrl

      build-vrl-playground:
        extends: [suite, rust]
        modules:
          - rust: { targets: [wasm32-unknown-unknown] }
        steps:
          - modules: all
          - prepare: { tools: wasm-pack }
          - run: |
              cd lib/vector-vrl/web-playground/
              wasm-pack build --target web --out-dir public/pkg
```

The modules read two of Vector's files. Vector pins its Rust toolchain:

```toml title="rust-toolchain.toml"
[toolchain]
channel = "1.100.0"
profile = "default"
```

and the root `Cargo.toml` (shortened here) is both the `vector` package and the workspace:

```toml title="Cargo.toml"
[package]
name = "vector"
version = "0.1.0"

[workspace]
members = [".", "lib/*", "vdev"]
```

Two jobs use [`toolchains: none`](/docs/inputs/#toolchains-none). `check-markdown` and `check-scripts` install Rust
only to run `vdev`, and build no crate. Listing `/rust-toolchain.toml` in their `inputs` hashes the pin, so a toolchain
bump still runs them, and a `Cargo.lock` change doesn't. `cigen validate` refuses `none` on a job whose steps run
`rustup` unless the job lists that pin. Without `none` the two jobs ran on 75 and 36 of the 100
commits. With it they ran on 56 and 14.

## What runs where

| Job                          | Vector's filter ran it | cigen ran it | Minutes a run |
| ---------------------------- | ---------------------: | -----------: | ------------: |
| `check-generated-docs`       |                     79 |           77 |          13.7 |
| `test` (unit tests)          |                     75 |           75 |          12.4 |
| TLS providers (each of four) |                     75 |           75 |    6.6 to 7.0 |
| `check-clippy`               |                     75 |           75 |           5.6 |
| `test-vrl`                   |                     76 |           76 |           4.1 |
| `build-vrl-playground`       |                     75 |           75 |           3.8 |
| `check-package-repositories` |                     36 |           32 |           2.7 |
| `check-docs`                 |                     17 |           45 |           0.9 |
| `check-fmt`                  |                     90 |          100 |           0.7 |
| `check-licenses`             |                     32 |           38 |           0.7 |
| `check-markdown`             |                     52 |           56 |           0.5 |
| `check-scripts`              |                      9 |           14 |           0.4 |
| `check-events`               |                     75 |           71 |           0.4 |
| `check-actionlint`           |                     17 |           43 |           0.2 |

The jobs that cost the most build or test the Rust code, and three quarters of Vector's commits change it, so both
sides run them on the same commits. The small checks run more often with cigen. Some of the extra runs follow a file
the job reads that its filter doesn't name, such as the `Makefile`, `vdev/Cargo.toml` or the VRL commit above. Others
come from inputs broader than they need to be:

- `check-docs` hashes all of `Cargo.lock`, so any dependency bump runs it. Only the VRL entry matters to it, and cigen
  can't hash one entry of a lockfile.
- `check-actionlint` installs actionlint with `prepare.sh`, which also installs tools with `cargo`. cigen can't tell
  which part of the script runs, so it adds the Rust toolchain's files to the job's hash.

The extra runs of these two jobs cost about 30 job-minutes over the 100 commits.

## Limits

- **The figures come from a replay.** `cigen replay` decides each job's run or skip from git history, assuming every
  run passed, on the first-parent history of `master`. Vector's filters are modelled by applying each job's filters to
  each commit's changed files. Pull requests with several pushes aren't modelled on either side.
- **The minutes are an estimate.** They use each job's mean time over eight of Vector's merge queue runs.
- **The port has run on GitHub Actions in a fork, with cigen 0.13.31.** The fork's jobs ran on standard
  `ubuntu-24.04` runners in place of the 8-core ones, and the fork's branch has none of Vector's other workflows. Every
  job ran and passed in [26 minutes](https://github.com/cigen-dev/vector/actions/runs/52060726906), Vector's own
  `check-fmt` and `check-actionlint` included. On an empty commit pushed next, all 17 jobs skipped, and the
  [run](https://github.com/cigen-dev/vector/actions/runs/52063432154) took 40 seconds. Vector's format check reads
  every file, so the port formats `.cigen/config.yml` with prettier and lists the generated
  `.github/workflows/ci.yml` in `.prettierignore`.
- **The first port had two gaps.** Reading `vdev`'s source while checking the replay, we found that `check-fmt` reads
  every file and that `check-generated-docs` runs targets in `website/Makefile`. The config above includes both. The
  port's `inputs` are written by hand, and cigen can't see inside `vdev`. Vector's filters miss files for the same
  reason. In your own port, check what each tool your steps run reads.
- **The config differs from Vector's workflows** in a few places:
  - The Datadog test upload and its token, the coverage mode and the `mold` linker setup are left out.
  - The caches for cargo binaries and npm tools are left out: the `rust` module caches `target/`.
  - `test-website` runs only in the merge queue and isn't ported.
  - cigen's gate replaces the `all-checks` job.

## Try it on your repository

[`cigen replay`](/docs/replay/) runs the same estimate on your own history, with no CI, and
[`cigen explain`](/docs/cli/) shows what each job's key covers. The [converting guide](/docs/converting/) takes an
existing workflow to a cigen config.

## Method

- **Vector's config:** read at
  [a95afb8c2](https://github.com/vectordotdev/vector/tree/a95afb8c281820c77e3fb974d17041442ac321dd) (23 December
  2026). `test.yml`, `unit-tests.yml` and `.github/actions/setup/action.yml` are 746 lines, 643 of them neither blank
  nor a comment. The ten filters the ported jobs use are 95 lines of `changes.yml`. The port is 222 lines, 196 of them
  neither blank nor a comment.
- **The replay:** the 100 first-parent commits on `master` from
  [aa0011609](https://github.com/vectordotdev/vector/commit/aa0011609b28b0fdebcb280ab48518548d8a289c) to a95afb8c2 (8
  to 23 December 2026): 1,700 job runs.
- **Minutes:** each job's mean time over eight merge queue runs of `test.yml`.
- **Correctness:** we listed every commit where cigen skipped a job that Vector's filter would have run, with the
  files it changed: 38 job runs on 11 commits. Two of those commits changed only workflow files. The others changed
  files the job doesn't read, such as end-to-end test code for `check-events` and `scripts/package-rpm.sh` for the
  Rust jobs. `check-package-repositories` skipped on changes to `prepare.sh` and to crate sources, since it builds only
  `vdev`, and it never runs `prepare.sh`.
