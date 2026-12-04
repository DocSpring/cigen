---
title: Roadmap
description: What's planned for cigen, in order. Nothing here is built yet.
---

cigen is being rebuilt as an agent-first CI compiler whose main job is skipping work that already passed, and getting that
right. This page lists what's planned. Nothing on it exists yet; what exists is on the other pages.

## In order

1. **Modules.** Packaged setups for common toolchains (Rust, pnpm and Node, Ruby and Bundler, Playwright, Docker builds,
   release matrices), each adding the inputs it knows about. A Rust module adds `rust-toolchain.toml` and `Cargo.lock`
   to the jobs that use Rust, and to no others.
2. **A planner job for GitHub Actions.** One cheap job computes every hash and looks them all up in one batch. Jobs that
   already passed never start a runner, and a final job counts "skipped" as passed for required checks. Under a merge
   queue, `main` reuses the results of the merge group it just tested instead of running those jobs again.
3. **Pluggable pass-record stores.** The GitHub Actions cache by default, self-hosted stores such as Redis and S3, and an
   open protocol. If a store can't be reached, everything runs.
4. **Agent tools.** `cigen plan`: which jobs will run or skip, and why. (The
   [JSON schemas](/docs/configuration/#json-schemas), [`cigen validate`](/docs/cli/#cigen-validate) with errors as JSON,
   [`cigen explain`](/docs/cli/#cigen-explain), which shows what a job's hash covers, and
   [`cigen expand`](/docs/cli/#cigen-expand), which prints the whole config as one file, are already built.)
5. **Prebuilt binaries** and Docker images with cigen installed. Generated workflows already install the release that
   generated them; v0.2.0 will be the first release with the archives they download.
6. **Hosted pass records on VisualCI.** A free account, signed in with GitHub, with records visible across branches,
   no 7-day eviction, batch lookup, and a history of why each job ran. Records hold hashes, job names and who wrote them,
   never code.
7. **CircleCI parity**: modules and the other features GitHub Actions has. Skipping in the setup workflow is built.
8. **Replay against real CI history.** [`cigen replay`](/docs/replay/) assumes every run passed today; reading which runs
   actually passed from a CI provider's history would make its estimate closer to what CI did.

## Not planned

Runners or compute, Docker layer or dependency caches, build-artifact caches, test selection inside a job, test
analytics, flaky-test tracking, merge queues, local CI runners, or a CI platform.
