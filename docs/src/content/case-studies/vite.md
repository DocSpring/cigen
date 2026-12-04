---
title: Vite
description:
  Vite's CI workflow as one cigen config, and an estimate from its last 100 commits of what cigen would have skipped,
  compared commit by commit with Vite's own changed-files filter.
project: vitejs/vite
repository: https://github.com/vitejs/vite
commit: c126c33a8bf9d7b7ad0adce2a37d8b434c6a76c3
studied: 2026-12-05
draft: true
---

<!--
Before publishing:
- 0.2.1 must be released: Vite's tracked symlinks to directories fail `cigen hash` in 0.2.0 (#97, fixed in #100).
- Rerun the replay with the released build and update the figures if anything moved.
- Check the Node versions in the config are still the latest of each line, or say on what date they were.
- If replay models Windows skipping by then, take the Windows figures from it and drop the hand count.
-->

Vite is a frontend build tool and dev server, written in TypeScript: a pnpm workspace of packages, with an end-to-end
test suite that runs against about 80 small apps in `playground/`. Its main branch is busy: 100 first-parent commits
between 11 November and 3 December 2026. Its CI already skips work. A `changed` job runs
[tj-actions/changed-files](https://github.com/tj-actions/changed-files), and when a commit changes only docs, Markdown,
`.github/` or create-vite's templates, the six-entry `test` matrix doesn't run at all.

We converted Vite's CI workflow to a cigen config without changing Vite, replayed its last 100 commits, and compared
what cigen would have skipped with what Vite's filter did skip.

**The estimate: 27 of 700 job runs skipped (3.9%), counting a pass only where Vite's real run of that job passed.** If
every run had passed, as `cigen replay` assumes, it's 30 (4.3%). Vite's filter skipped 42 (6.0%) over the same commits.
So for Vite, cigen would skip less than the filter it already has, and the reasons are below: one of them is a skip
cigen gets right and the filter doesn't.

The figures come from `cigen replay` built from `main`, with features that come in 0.2.1 (unreleased, on `main`). In
0.2.0, Vite's symlinks to directories fail `cigen hash` ([#97](https://github.com/DocSpring/cigen/issues/97), fixed in
[#100](https://github.com/DocSpring/cigen/pull/100)), so every job would fail before it started.

## The project's CI

`.github/workflows/ci.yml` runs on every push to `main` and to release and feature branches, and on every pull request:

| Job                          | What it does                                                                                                |
| ---------------------------- | ----------------------------------------------------------------------------------------------------------- |
| Get changed files            | Runs the changed-files filter and decides whether `test` runs                                               |
| Build&Test                   | Builds, then unit and end-to-end tests: Node 20, 22, 24 and 26 on Ubuntu, plus macOS and Windows on Node 26 |
| Build & Test Passed / Failed | Report the matrix's result as one check                                                                     |
| Lint                         | Builds, then oxlint, the oxfmt check, typecheck and the docs build                                          |

The filter is this list, passed to tj-actions/changed-files v47.0.6 (commit `9426d40`), which matches it with micromatch
4.0.8 and the options `dot` and `noext`. `test` is skipped when every changed file matches it (`only_changed`):

```text
docs/**
.github/**
!.github/workflows/ci.yml
packages/create-vite/template**
**.md
```

Lint has no filter: it runs on every commit.

## The conversion

The whole config, written by reading `.github/workflows/ci.yml` at the commit above:

```yaml
# cigen.yml
provider: github

input_groups:
  # What building and testing Vite reads: the packages (create-vite's templates included,
  # since its test lists their files), the playground the e2e tests run, the test configs and
  # pnpm's patches, and .gitattributes for line endings. cigen adds every package.json and
  # pnpm-lock.yaml itself.
  vite:
    - '/packages/**'
    - '/playground/**'
    - '/vitest.config.ts'
    - '/vitest.config.e2e.ts'
    - '/patches/**'
    - '/pnpm-workspace.yaml'
    - '/.gitattributes'

workflows:
  ci:
    github:
      name: CI
      on:
        push:
          branches:
            - main
            - release/*
            - feat/*
            - fix/*
            - perf/*
            - 'v[0-9]+'
            - 'v[0-9]+.[0-9]+'
        pull_request: {}
        workflow_dispatch: {}
      env:
        NODE_OPTIONS: --max-old-space-size=6144
        PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD: '1'
        VITEST_SEGFAULT_RETRY: 3
      permissions: {}
      concurrency:
        group: ${{ github.workflow }}-${{ github.event.number || github.sha }}
        cancel-in-progress: true
    jobs:
      test:
        inputs: '@vite'
        github:
          name: 'Build&Test: node-${{ matrix.node_version }}, ${{ matrix.os }}'
          runs-on: ${{ matrix.os }}
          timeout-minutes: 20
          strategy:
            fail-fast: false
            matrix:
              os: [ubuntu-latest]
              # Exact versions: cigen hashes a version as written, so `26` would keep
              # skipping after Node 26.15 ships.
              node_version: ['20.20.2', '22.23.5', '24.23.0', '26.14.0']
              include:
                - { os: macos-latest, node_version: '26.14.0' }
                - { os: windows-latest, node_version: '26.14.0' }
        checkout:
          persist-credentials: false
        steps:
          - name: Install pnpm and node ${{ matrix.node_version }}
            if: "!startsWith(matrix.node_version, '20.')"
            uses: pnpm/setup@731dfb6463bbd11c11fd0ee11fe00ed0e36d48a1 # v3.2.0
            with:
              runtime: node@${{ matrix.node_version }}
              cache: true
          - name: Install pnpm and node 26 for builds
            if: "startsWith(matrix.node_version, '20.')"
            uses: pnpm/setup@731dfb6463bbd11c11fd0ee11fe00ed0e36d48a1 # v3.2.0
            with:
              runtime: node@26.14.0
              cache: true
          - name: (non-windows) Set Playwright path and Get playwright version
            if: runner.os != 'Windows'
            run: |
              echo "PLAYWRIGHT_BROWSERS_PATH=$HOME/.cache/playwright-bin" >> $GITHUB_ENV
              PLAYWRIGHT_VERSION="$(pnpm ls --depth 0 --json -w playwright-chromium | jq --raw-output '.[0].devDependencies["playwright-chromium"].version')"
              echo "PLAYWRIGHT_VERSION=$PLAYWRIGHT_VERSION" >> $GITHUB_ENV
          - name: (windows) Set Playwright path and Get playwright version
            if: runner.os == 'Windows'
            shell: pwsh
            run: |
              echo "PLAYWRIGHT_BROWSERS_PATH=$HOME\.cache\playwright-bin" >> $env:GITHUB_ENV
              $env:PLAYWRIGHT_VERSION="$(pnpm ls --depth 0 --json -w playwright-chromium | jq --raw-output '.[0].devDependencies["playwright-chromium"].version')"
              echo "PLAYWRIGHT_VERSION=$env:PLAYWRIGHT_VERSION" >> $env:GITHUB_ENV
          - name: Cache Playwright's binary
            uses: actions/cache@55cc8345863c7cc4c66a329aec7e433d2d1c52a9 # v6.1.0
            with:
              key: ${{ runner.os }}-playwright-bin-v1-${{ env.PLAYWRIGHT_VERSION }}
              path: ${{ env.PLAYWRIGHT_BROWSERS_PATH }}
              restore-keys: |
                ${{ runner.os }}-playwright-bin-v1-
          - name: Install Playwright
            run: pnpm playwright install chromium
          - name: Build
            run: pnpm run build
          - name: Set node version to ${{ matrix.node_version }}
            if: "startsWith(matrix.node_version, '20.')"
            run: pnpm runtime set node ${{ matrix.node_version }} -g
          - name: Test unit
            run: pnpm run test-unit
          - name: Test serve
            run: pnpm run test-serve
          - name: Test serve (bundled dev)
            run: pnpm run test-serve-bundled
          - name: Test build
            run: pnpm run test-build

      test-passed:
        needs: test
        github:
          if: (!cancelled() && !failure())
          runs-on: ubuntu-slim
          name: Build & Test Passed or Skipped
        steps:
          - run: echo "Build & Test Passed or Skipped"

      test-failed:
        needs: test
        github:
          if: (!cancelled() && failure())
          runs-on: ubuntu-slim
          name: Build & Test Failed
        steps:
          - run: echo "Build & Test Failed"

      lint:
        # oxlint and oxfmt check the whole tree (oxfmt formats YAML too, .github/ included),
        # and the docs build reads docs/, so every tracked file is an input.
        inputs: ['**']
        github:
          name: 'Lint: node-26, ubuntu-latest'
          timeout-minutes: 10
        checkout:
          persist-credentials: false
        steps:
          - name: Install pnpm and node 26
            uses: pnpm/setup@731dfb6463bbd11c11fd0ee11fe00ed0e36d48a1 # v3.2.0
            with:
              runtime: node@26.14.0
              cache: true
          - name: Build
            run: pnpm run build
          - name: Lint
            run: pnpm run lint
          - name: Check formatting
            run: pnpm format && git diff --exit-code
          - name: Typecheck
            run: pnpm run typecheck
          - name: Test docs
            run: pnpm run test-docs
```

How to read it:

- **`test` hashes the code it builds and tests**: `packages/` (create-vite's templates included), `playground/`, the two
  Vitest configs, pnpm's patches and the workspace file. cigen adds every `package.json` and `pnpm-lock.yaml` itself,
  and the job's own definition, so a change to its steps or its matrix reruns it.
- **The matrix is GitHub's own**, passed through in a `github:` block. cigen hashes each entry into the job's hash, so
  an entry that failed never reuses another entry's pass.
- **The Node versions are exact.** Vite's matrix says `20`, `22`, `24` and `26`, and `pnpm/setup` installs the latest
  release of each line. From 0.2.1 (unreleased, on `main`), cigen's `node` module resolves a loose Node version to the
  newest release when hashing, but Vite installs Node with `pnpm/setup` from a matrix value, and cigen hashes that value
  as it's written. With `26`, the jobs would keep skipping after Node 26.15 shipped. So the config pins the latest of
  each line on 5 December 2026: 20.20.2, 22.23.5, 24.23.0 and 26.14.0. The cost is that someone has to bump them, where
  Vite's CI picks up a new release by itself.
- **Lint's inputs are every tracked file.** oxlint and oxfmt check the whole tree, oxfmt formats YAML under `.github/`
  too, and the docs build reads `docs/`. So lint never skips, as now.
- **The two reporting jobs keep their `if:`**, so they run as they do now. Replay leaves them out, because their `if:`
  depends on how `test` ended.

## The estimate

`cigen replay` walks the last 100 first-parent commits of `main`, computes each job's hash at every commit with the
config above, and counts a job as skipped when that hash already ran on an earlier commit of the replay.

Replay assumes every run passed. For Vite that's far from true: 55 of the 100 push runs in the window failed, mostly on
Windows (43 of the 93 runs that included Windows had it fail), and a job on Ubuntu or macOS failed in 20 runs. A failed
run records no pass, so the next commit with the same hash runs that job again. To adjust for that, we took each skip in
the replay and checked Vite's real run of the commit it would have reused. Where that matrix entry failed, it counts as
a run.

| Job                    | Ran (adjusted) | Skipped (adjusted) | Skipped (every run passed) |
| ---------------------- | -------------- | ------------------ | -------------------------- |
| Build&Test (6 entries) | 573            | 27                 | 30                         |
| Lint                   | 100            | 0                  | 0                          |
| **Both jobs**          | 673            | **27 (3.9%)**      | 30 (4.3%)                  |

`test` skips on six commits: five docs changes, and one that changed only `.github/workflows/bot.yml`. Each skip saves
five entry runs: replay counts a Windows runner as never skipping (below). Three of those entry runs come back in the
adjusted figure: Node 20 on 25 November, and macOS on 26 and 27 November, after their last run had failed.

In minutes, using the median successful duration of each job in the window (Node 20 2.6, Node 22 2.3, Node 24 2.2, Node
26 on Ubuntu 2.2, macOS 4.5, Windows 3.6, lint 1.2), the 27 skipped runs come to about 71 of roughly 1,860 job minutes
(3.8%). A job cigen skips on GitHub Actions still starts a runner, checks out and hashes before it stops (in cigen's own
CI that takes a median of 28 seconds), which a job Vite's filter skips doesn't. The planner in 0.2.1 (`skip: planner`),
which gives a skipped job no runner, wouldn't change that for `test`: it leaves out jobs that run GitHub's own matrix.
Moving `test` to a cigen `matrix:` would let the planner plan each instance on its own.

### Commit by commit, against Vite's filter

Vite's filter skipped `test` on seven commits. cigen skips it on six of the same seven, and on no others.

- **Where the filter skips something cigen runs.** One commit, 39452c4f7 on 26 November, changed only
  `packages/create-vite/template-react-ts/README.md`. The filter matched it through `**.md` and skipped `test`. But
  create-vite's `cli.spec.ts` reads that README: it checks that the file mentions "Expanding the Oxlint configuration"
  and doesn't mention ESLint. Both checks still held after the edit, so skipping hid no failure. cigen runs `test`
  there, because the README is under `packages/`, which `test` reads. That's the case cigen is built for: it hashes what
  a job reads, rather than guessing from paths what can't matter. The filter was right on 99 of 100 commits, and on the
  hundredth it happened not to matter.
- **Windows.** Replay counts the Windows entry as always running, as it did before cigen could install on Windows, so
  on the six commits it runs where the filter skipped it. From 0.2.1 (unreleased, on `main`), a Windows job skips
  once it's generated by a release with Windows builds ([#45](https://github.com/DocSpring/cigen/issues/45)). Counted
  by hand with the same adjustment, the Windows entry would skip on four of the six commits (its run on the commit
  before the other two had failed): 31 skipped runs (4.4%), or 36 (5.1%) if every run passed. Windows is about 19% of
  Vite's test and lint minutes a commit.
- **After a failure.** On the three commits above, the filter skipped `test` after the last run of `test` had failed
  Node 20 or macOS, so a docs commit showed a green check over code whose last run was red. cigen reruns those entries,
  because their hash has no pass.
- **Where cigen skips more.** Nowhere, in these 100 commits. cigen would skip `test` on a commit that also changed
  something outside both lists, such as `scripts/` or a root config that `test` doesn't read, where the filter runs
  everything because one file didn't match. No commit in the window did that.

The breakdown of the difference, 42 entry runs against 27: 6 for 39452c4f7, 6 for Windows (2 once Windows skips from
0.2.1) and 3 after failures.

The filter's `packages/create-vite/template**` line matches no file inside the templates: micromatch treats a `**` that
isn't a whole path segment as `*`, so it matches the template directories' own paths but nothing under them. tj-actions'
README says matching under a directory needs a globstar segment, such as `dir_name/**`. Template changes skip only
through `**.md`, which is why six commits touched templates and only 39452c4f7 skipped. Had the line matched as it
reads, the filter would also have skipped `test` on 3dfda2496, which changed seven template files and nothing else, and
`cli.spec.ts` scaffolds and checks those templates.

### What the estimate assumes

- **Every commit is a push of its own.** 93 of the 100 commits have their own push run; the other seven came in a push
  with a later commit. Every commit cigen skips on had its own run.
- **One branch.** Only `main`'s first-parent history is replayed. Pull requests aren't modelled.
- **A pass expires after 7 days unused**, as GitHub's cache evicts it, measured by commit dates. Turning expiry off
  (`--no-expiry`) gives the same 30.
- **The adjustment is conservative.** Where the commit before a skip had no real result for an entry (Vite's filter had
  skipped it too), it counts as a run.

To run it yourself, clone Vite, save the config above as `cigen.yml` outside the clone, and run:

```sh
cigen replay --config path/to/cigen.yml --repo path/to/vite --last 100
```

## What the conversion found

- **Vite's symlinks to directories failed `cigen hash`** ([#97](https://github.com/DocSpring/cigen/issues/97)). Vite
  tracks six symlinks in its tests and playground, two of them to directories, and hashing one failed with "Is a
  directory", so every job would have failed at the hash step. Fixed in
  [#100](https://github.com/DocSpring/cigen/pull/100), from 0.2.1 (unreleased, on `main`): a symlink hashes by its text
  and what it points to.
- **Our first config for lint missed inputs.** It listed `docs/`, `scripts/`, Markdown and the lint configs, and replay
  skipped lint on the `.github/workflows/bot.yml` commit. But oxfmt formats YAML, so that file was an input. That was
  our mistake, not cigen's, and it's the kind cigen can't catch: a tool that reads files nobody named. Lint now hashes
  every file.
- **Node versions have to be pinned by hand**, as above: cigen doesn't resolve a `26` that a step passes to its own
  install. Installing Node through the `node` module, with a cigen `matrix:` for the versions, would let cigen resolve
  them.
- **The Windows entry needs 0.2.1** ([#45](https://github.com/DocSpring/cigen/issues/45)). From 0.2.1 the generated
  install step installs cigen's Windows build under Git Bash, and the entry skips like the others. Generated by 0.2.0,
  which has no Windows build, it fails at the install step.

## What a maintainer would notice

- The workflow grows from 185 lines to 332: each job gains steps to install cigen, hash, check the skip cache and record
  a pass.
- The `changed` job and its filter go away, and with them the list to keep up to date. In exchange, `test`'s inputs are
  a list too, of what it reads rather than what it doesn't.
- The Node versions need bumping when a new release of each line ships.
- Vite pins every action by commit SHA. The generated steps use `actions/checkout@v4`, `actions/cache/restore@v4` and
  `actions/cache/save@v4` by tag ([#32](https://github.com/DocSpring/cigen/issues/32) covers the old checkout version),
  and the install step downloads a cigen release and checks its SHA-256.
- A skipped job reports success, so `Build & Test Passed or Skipped` and branch protection behave as now.
- For Vite as it is today, the case for switching is correctness and less to maintain, not minutes: its filter already
  skips the docs commits that make up most of what cigen would skip.
