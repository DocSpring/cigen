---
title: cigen 0.2.1
description:
  CircleCI jobs skip, a new Rust release reruns the jobs that build with it, and matrix entries skip one by one. What's
  in cigen 0.2.1, and what still doesn't work.
published: 2026-12-05
draft: true
---

<!--
Draft until 0.2.1 is tagged. Before publishing:
- Check the "Pending" items against what merged: the GitHub planner job (#90), passes for CircleCI jobs with
  `parallelism` (#99), symlink hashing (#100). Move each one that landed into its section and out of the list; delete
  the list if all three did.
- If #90 landed, rewrite the first known limit (a skipped GitHub job still starts a runner).
- Check every link and the install line against the released docs, and set `published` to the release date.
-->

cigen 0.2.1 is out. The [0.2.0 release](/blog/cigen-0-2-0/) skipped jobs on GitHub Actions only. This one adds
CircleCI, fixes the false skip we warned about in 0.2.0's limits (a new Rust release didn't rerun anything), and makes
matrix entries skip one by one.

```sh
curl -fsSL https://cigen.dev/install.sh | sh
```

## CircleCI jobs skip

CircleCI can't skip a job from inside it, so cigen decides before the jobs exist. The generated setup workflow installs
cigen, hashes every job, looks up each hash in the CircleCI cache (on the pipeline's branch, then `main`), and continues
the pipeline without the jobs that already passed. A skipped job never starts, so it costs nothing. `cigen_gate`
stands for the skipped jobs as the one required check, since a job that's left out doesn't appear in CircleCI at all.
[Skipping on CircleCI](/docs/skipping/#on-circleci) has the details.

A job's `circleci:` block now reaches the generated job (`working_directory`, `shell`, `machine` and the rest), and a
job with no `image` runs in `cimg/base`, where 0.2.0 wrote a GitHub runner label as its image.

## A new Rust release reruns the jobs that use it

In 0.2.0, a floating toolchain such as `stable` was hashed as the word `stable`, so a job kept skipping after a new Rust
release (#46). Now the `rust` module resolves the channel when it hashes a job: `cigen hash` fetches the channel's
current manifest checksum from `static.rust-lang.org`. If the fetch fails, the job runs. `cigen explain` shows what each
channel resolved to, and `cigen replay` resolves channels as of each commit's date.

This covers the `rust` module's toolchain. A toolchain a step installs itself, a loose Node version (`22`, an
`engines.node` range) and a moving image tag (`rust:latest`) are still hashed as written, so pin those
([known gaps](/docs/inputs/#known-gaps)).

## Matrix entries skip one by one

On GitHub Actions, each instance of a cigen `matrix:` job now has its own hash and skips on its own, so changing one
entry reruns only that entry. In 0.2.0 every instance ran on every commit. Instances also get their entry's values
anywhere the job says `${{ matrix.<key> }}`, including module parameters, so `rust: { toolchain: '${{ matrix.rust }}' }`
installs each entry's toolchain.

## Which runs record a pass

On GitHub Actions, a job records its pass only under `push`, `pull_request`, `merge_group`, `workflow_dispatch` and
`schedule`. Under `issue_comment`, `pull_request_target`, `workflow_run` and the rest, a job runs on input it doesn't
control, usually with `main`'s cache, so it may skip on a pass but never saves one. A scheduled run never skips: a
nightly build exists to catch what changed outside the repository.

## New modules

- **`services`** runs Postgres, Redis or MySQL beside the job, waits until each accepts connections, and sets the
  variables a job connects with ([services](/docs/modules/#the-services-module)).
- **`kache`** caches Rust compiles with [kache](https://github.com/kunobi-ninja/kache), at a pinned release
  ([kache](/docs/modules/#the-kache-module)).

`cigen validate` now expands modules for every provider, as `generate` does, so a config that validates generates. Job
and step `env` values may be numbers or booleans. The full list is in the
[changelog](https://github.com/DocSpring/cigen/blob/main/CHANGELOG.md).

## Upgrading from 0.2.0

- Every job runs once after upgrading: cigen's version is part of every hash. Jobs that use the `rust` module with a
  floating toolchain will also rerun with each Rust release from now on.
- The `rust` module refuses a `rust-toolchain.toml` with no `channel`, because rustup would fall back to whatever the
  runner has. Add `channel = "stable"` (or a version) under `[toolchain]`.
- On CircleCI, enable dynamic config ("setup workflows") in the project's settings, and make `cigen_gate` the required
  check.

## Pending

These may land before 0.2.1 is tagged:

- A planner job for GitHub Actions, so skipped jobs never start a runner (#90).
- Passes for CircleCI jobs with `parallelism` (#99).
- Hashing tracked symlinks, which currently stops `cigen hash` when a link points at a directory (#97, #100).

## What doesn't work yet

- On GitHub Actions, a skipped job still starts a runner: it checks out, installs cigen and hashes before it skips.
- On CircleCI, a job with `parallelism`, one that uses pipeline values (`<< pipeline.* >>`) or needs a job that does,
  and each instance of a cigen `matrix:` job always run. CircleCI's cache is shared by every branch, so anyone who can
  push can still write a pass that `main` will trust.
- A CircleCI scheduled pipeline still skips jobs that passed: the never-skip-on-schedule rule is GitHub's only.
- A Windows runner never skips ([#45](https://github.com/DocSpring/cigen/issues/45)).
- Passes live in each provider's cache: scoped by branch, evicted after 7 days unused on GitHub and 15 days after saving
  on CircleCI.

If cigen skips a job it shouldn't have, please [open an issue](https://github.com/DocSpring/cigen/issues/new/choose).
That's the bug we most want to hear about.
