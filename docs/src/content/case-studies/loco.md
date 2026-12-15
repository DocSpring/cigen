---
title: Loco
description:
  Loco's CI ported to cigen at half the YAML, and replayed over 85 commits. The port runs loco-new's tests on core
  changes that Loco's path filters skip, which catches more and costs more runner time.
project: loco-rs/loco
repository: https://github.com/loco-rs/loco
commit: 40833bf130248100e069ba17a26f7381ed08ac24
studied: 2026-12-16
draft: true
---

<!--
Not for publishing as it stands: the config is half the size, but the skipping costs more runner minutes than Loco's
own path filters (CLAUDE.md, "Docs and website": never publish a study whose result is bad or neutral for cigen).

The port is ~/Notes/Agents/cigen/loco-port/cigen.yml, and cigen-replay.yml is the same config with each job's original
workflow file added as an input (not public). The replays ran with a binary built from main at 6354d5b9, plus the fix
for `toolchain: msrv` on a root package that inherits its own workspace's `rust-version`. Durations are medians of
6 successful master runs of each job.
-->

Loco is a web framework for Rust in the style of Rails. Its repository holds the `loco-rs` crate, two workspace members
(`loco-gen`, the code generator, and `xtask`), the `loco` CLI that creates new apps (`loco-new`, a workspace of its
own) and two example apps.

We ported the five workflows that build and test the code to one cigen config, without changing Loco. Then we replayed
the 85 first-parent commits from Loco 1.0.0 (29 July 2026) to the commit above. Earlier commits have a different
`examples/` layout, which the config doesn't fit.

**The config is half the size: 192 lines against 388.** Skipping is a mixed result. Against running every job on every
commit, the port saves 19% of runner minutes at best. Against Loco's own `paths:` filters, it costs 39% more at best:
it runs loco-new's tests on changes to the core crate, which they build against and the filters leave out.

## The project's CI

| Workflow                | Jobs                                                                                                           | Runs on                                     |
| ----------------------- | -------------------------------------------------------------------------------------------------------------- | ------------------------------------------- |
| `loco-rs-ci.yml`        | `style`, `check`, `build`, `test`, `test-without-embedded-assets`, `supply-chain`, `test-examples` (2), `msrv` | every push and pull request                 |
| `loco-rs-ci-sanity.yml` | `sanity`                                                                                                       | every push and pull request                 |
| `loco-gen-ci.yml`       | `style`, `test` (with Postgres)                                                                                | changes to `loco-gen/**` and five templates |
| `loco-new.yml`          | `style`, `test` (Ubuntu and Windows)                                                                           | changes to `loco-new/**` or `loco-gen/**`   |
| `lint-future.yml`       | `lint-future` (stable and beta)                                                                                | weekly                                      |

Each of the 14 jobs checks out the code, installs a toolchain with `dtolnay/rust-toolchain` and, in all but one, sets
up `Swatinem/rust-cache`. Five install a tool with `cargo install` or `taiki-e/install-action`. Every job repeats
`runs-on: ubuntu-latest` and a `permissions` block. The setup steps and those two keys take 179 of the 321 lines in
the five files' jobs.

The port leaves out `docs.yml` and `evals.yml`, which build the website and grade an agent skill, and
`loco-gen-deploy.yml`, a nightly deploy test.

## The port

The `rust` module replaces the toolchain, cache and tool steps with one line per job. `toolchain: msrv` reads
`rust-version` from `Cargo.toml` at each commit, where Loco's `msrv` job had a step that grepped it. The `services`
module defines the Postgres service and sets `DATABASE_URL`. A template sets `LOCO_DEV_MODE_PATH` for the three jobs
whose apps build against the checkout, and `triggers:` replaces each workflow's `on:` block. Jobs with no inputs, such
as `supply-chain`, run on every push.

```yaml
# fragment
gen-test:
  needs: gen-style
  extends: dev_mode
  toolchains: [rust]
  modules:
    - rust: { path: loco-gen, tools: [sea-orm-cli] }
    - services:
        {
          postgres:
            {
              version: latest,
              env: { POSTGRES_DB: postgres_test },
              port: default,
            },
        }
  inputs:
    - '@core'
    - '@new'
    - '/examples/*/migration/src/lib.rs'
    - '/examples/*/frontend/src/routes.tsx'
  steps:
    - run: cargo install --path ../loco-new
      working-directory: ./loco-gen
    - run: cargo test --all-features
      working-directory: ./loco-gen
```

In Loco's workflow the same job is 35 lines.

`loco-rs` commits no `Cargo.lock`, so no hash covers a dependency's new release, and `cigen validate` warns about it.
The port adds a nightly schedule, and a scheduled run runs every job.

For the replay, each job also lists its original workflow file as an input. A replay applies one config to every
commit, so a change to Loco's workflows in its history stands in for the config change a cigen user would make.

## The estimate

| Replay                                     | Job runs | Runner minutes |
| ------------------------------------------ | -------- | -------------- |
| Every job on every commit                  | 1,275    | 13,821         |
| Loco's own triggers                        | 1,025    | 8,033          |
| The port, image and action tags held fixed | 991      | 11,184         |
| The port, by default                       | 1,113    | 13,375         |

The two port rows differ in what replay assumes about tags. Four jobs use an image or action by tag or branch
(`postgres:latest`, `actions/setup-node@v7`, `mozilla-actions/sccache-action@v0.0.11`,
`jlumbroso/free-disk-space@main`). Nothing records where a tag pointed in the past, so by default replay counts those
jobs as running on every commit. Holding the tags fixed gives the upper bound.

### Why the port runs more than Loco's filters

loco-new's tests generate apps with `loco new` and build them, with `loco-rs` taken from the checkout
(`LOCO_DEV_MODE_PATH`). A change to the core crate can break them. Loco's filter runs them only when `loco-new/**` or
`loco-gen/**` changes, on 47 of the 85 commits. The port names the core as an input, so they run on 70. Those are the
most expensive jobs in the project: 38 minutes on Ubuntu and 77 on Windows. loco-gen's test builds apps the same way,
and runs on 67 commits against the filter's 17.

Rust 1.100 came out on 12 November and added clippy's `empty_enums` lint, which failed the generated app in
loco-new's tests on master. The next push, on 27 November, changed only `deny.toml`, and it ran none of loco-new's
tests. A fix landed three hours later. In the port, `toolchain: stable` is hashed as the release it resolves to, so
the new stable reruns loco-new's jobs on that push.

### What the estimate assumes

- Every commit is a push of its own, and every run passes.
- A job's duration is the median of its last six successful runs on master.
- Windows jobs count as skipping like any other.
