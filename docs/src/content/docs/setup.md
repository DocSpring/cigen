---
title: Set up cigen in a repository
description:
  Step-by-step instructions for a coding agent converting a repository's CI to cigen, from install to the report for the
  human.
---

These steps are written for a coding agent asked to set up cigen in a repository. A person can follow them too. Each
step links the page with the details. They describe cigen 0.3.0, where skipping works on GitHub Actions and CircleCI.

## 1. Install cigen

```sh
curl -fsSL https://cigen.dev/install.sh | sh
cigen --version
```

The script installs `cigen` and its two provider plugins into `~/.local/bin` and says so if that isn't on your `PATH`
([install](/docs/install/)).

## 2. Read the existing CI

Read every workflow in `.github/workflows/` (and `.circleci/config.yml`, if there is one). For each job, note:

- what it runs, and the files its result depends on: the sources, tests and config it reads, and the scripts its steps
  call;
- the setup steps it repeats: installing a toolchain, installing dependencies, caching;
- GitHub-only settings: triggers (`on:`), `permissions`, `concurrency`, `strategy`, `timeout-minutes`, `if:`;
- which jobs need which.

Leave workflows alone that don't run on pushes and pull requests (releases, schedules, manual runs) unless the human
asked for them. cigen only writes the files it generates and never deletes one, so a workflow you leave out stays as it
is.

## 3. Write the config

Write `cigen.yml` at the repository root, or split the same document into files under `.cigen/` when there are many jobs
([configuration](/docs/configuration/)). Start from the example in the [quick start](/docs/quick-start/).
[Convert existing workflows](/docs/converting/) maps each part of a hand-written workflow onto cigen, and lists the
pitfalls conversions hit.

- `provider: github`. Each workflow becomes `.github/workflows/<name>.yml`, named after its key under `workflows`.
- Copy each job's steps. A `uses:` step stays a `uses:` step, and keys such as `if:`, `id:` and `shell:` on a step are
  kept ([steps and commands](/docs/steps-and-commands/)).
- Give each job `inputs`: globs, or `@group` references to shared `input_groups`, covering the files its result depends
  on ([inputs](/docs/inputs/)). A job without `inputs` runs every time. When unsure, include more: an extra input only
  costs a rerun, and a missing one can skip a job that should have run.
- You don't need to list the job's own definition, the scripts its steps name, lockfiles, toolchain pins or
  `package.json` files: cigen adds those itself ([derived inputs](/docs/inputs/#derived-inputs)). Files a script reads
  aren't followed, so list those.
- Replace repeated setup with a module where one fits ([modules](/docs/modules/)): `rust` (toolchain, cargo cache),
  `node` (Node, the package manager, a frozen install, its cache) and `playwright` (browsers, after `node`).
- **Pin what cigen can't resolve.** cigen hashes what a floating version points to today: the `rust` module's channel
  (`stable`), the `node` module's loose version on GitHub (`22`, `lts/*`) and an image's tag
  ([floating toolchains](/docs/skipping/#floating-toolchains), [moving image tags](/docs/skipping/#moving-image-tags)),
  so a new release reruns the job. What a step installs itself is hashed by its words, so a job whose inputs haven't
  changed keeps skipping after a new release of it ships. Pin:
  - a toolchain a step installs itself, not through a module (`dtolnay/rust-toolchain@1.91.1`, `setup-node` with
    `22.12.0`), or move it to the module;
  - tools a step installs, with their version (`cargo install --locked cargo-x@1.2.3`);
  - a private image, by digest: cigen can't look up its tag, so its job runs every time until it's pinned.

  If the project wants a step to follow a moving version, keep it, tell the human those jobs can skip when they should
  have run, and list them in your report.

- Put GitHub-only keys in a `github:` block: the workflow's `on:`, `permissions` and `concurrency` in the workflow's
  block, and a job's `strategy`, `timeout-minutes` or `if:` in the job's ([jobs](/docs/jobs/)).
- Keep `needs` as it was. A job's hash includes the hashes of the jobs it needs, so a changed build reruns the tests
  that use it.
- A workflow's `paths` or `paths-ignore` filter decides by what changed since the last commit. Prefer moving those
  patterns into the jobs' `inputs`, which decide by what last passed.

## 4. Validate until clean

```sh
cigen validate --format json
```

Each error has the file, the key path, a message and a suggestion. Fix them and run it again until `valid` is `true`
([`cigen validate`](/docs/cli/#cigen-validate)).

## 5. Check each job's inputs

```sh
cigen explain <job>
```

For every job, check that each input matches the files you meant and none matches nothing, and read what cigen derived
([`cigen explain`](/docs/cli/#cigen-explain)). Watch for a glob that matches no files, or one that matches build output.

## 6. Estimate the skipping

```sh
cigen replay --last 100 --config cigen.yml
```

Replay applies the config to the last 100 commits and counts the job runs cigen would have skipped
([estimate skipping](/docs/replay/)). Pass `--config` (or `--config .cigen`) because the config isn't in the history
yet. It's an estimate from a model: it assumes every run passed and every commit was pushed on its own, which overstates
the skips on the branch, and it doesn't model pull requests. The [model](/docs/replay/#the-model) lists every
assumption.

## 7. Generate and commit

```sh
cigen generate
```

Delete each original workflow file you converted, unless its replacement has the same name (cigen overwrites that one),
or both run. Commit the config (`cigen.yml` or `.cigen/`), the generated workflows and everything generate writes in
`.github/cigen/` together: the jobs run the scripts there (`install.sh`, `record.sh` and the like) from the checkout, so
a job fails if they aren't committed. Never edit a generated file by hand: change the config and generate again.
Generated jobs install the cigen release that generated them, and every job with `inputs` runs on its first push, then
skips when its inputs are unchanged ([skipping](/docs/skipping/)).

Exclude the generated files from the project's formatters and hooks: the workflows cigen wrote in `.github/workflows/`
(or `.circleci/`) and everything in `.github/cigen/`. A formatter that rewrites them (yamlfmt reindents sequences,
beautysh reindents scripts) makes the commit differ from what `cigen generate` writes, and the next generate undoes it.
The scripts in `.github/cigen/` start with `#!/bin/sh` and pass `shellcheck -s sh`, so a shellcheck hook can still check
them.

## 8. Tell the human

Report:

- **What was converted:** the workflows and jobs, the modules used, and any workflow you left alone and why.
- **What can't skip, and why:** jobs without `inputs`, and jobs that always run for a reason `cigen generate` or
  `cigen explain` gave.
- **What can't skip safely:** jobs whose steps install a floating toolchain or tool version themselves. They can skip
  after a new release ships, until their inputs change.
- **What you pinned:** each version you made exact, so the human can review it.
- **The replay estimate:** the numbers `cigen replay` printed, with its own caveats, called an estimate.
- **What to expect:** a skipped job still starts a runner, checks out and hashes before it skips, and passes live in the
  GitHub Actions cache, scoped by branch and evicted after 7 days unused.

Every docs page is also served as Markdown (add `.md` to its address), and [`/llms-full.txt`](/llms-full.txt) has them
all in one file.
