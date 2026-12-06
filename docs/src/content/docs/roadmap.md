---
title: Roadmap
description: What's planned for cigen, in order.
---

cigen is being rebuilt as an agent-first CI compiler whose main job is skipping work that already passed, and getting that
right. This page lists what's planned, in order. What's released is on the other pages.

## In order

1. **More modules.** Packaged setups that each add the inputs they know about. `rust`, `node` and `playwright` are in
   0.2.0, and [`services`](/docs/modules/#the-services-module) (Postgres, Redis, MySQL),
   [`ruby`](/docs/modules/#the-ruby-module) and [`kache`](/docs/modules/#the-kache-module) are in 0.2.1. From 0.2.2
   (unreleased), kache can also share compiles through an S3-compatible remote. Next: Docker builds, release matrices
   and an S3-compatible pass store.
2. **The planner for GitHub Actions.** [`skip: planner`](/docs/skipping/#the-planner) is in 0.2.1: one job
   hashes every job and looks each up before any starts, jobs that already passed never start a runner, and
   `cigen_gate` is the one required check. Next: planning each entry of a GitHub matrix job, and, under a merge queue,
   `main` reusing the results of the merge group it just tested instead of running those jobs again.
3. **Pluggable pass-record stores.** The GitHub Actions cache by default, and from 0.2.1 any store that speaks cigen's
   HTTP pass-record protocol, for a GitHub workflow with `skip: planner`
   ([an HTTP pass store](/docs/skipping/#an-http-pass-store)). Next: self-hosted stores such as Redis and S3. If a store
   can't be reached, everything runs.
4. **Agent tools.** [`cigen plan`](/docs/cli/#locally), run locally, previews what the GitHub planner does with each job,
   and why; it's in 0.2.1. Next: the same preview reading a pass store you can reach from your machine, so it
   can say which jobs passed before. (The [JSON schemas](/docs/configuration/#json-schemas),
   [`cigen validate`](/docs/cli/#cigen-validate) with errors as JSON, [`cigen explain`](/docs/cli/#cigen-explain), which
   shows what a job's hash covers, and [`cigen expand`](/docs/cli/#cigen-expand), which prints the whole config as one
   file, are already built.)
5. **Hosted pass records on VisualCI.** A free account, signed in with GitHub, with records visible across branches,
   no 7-day eviction, batch lookup, and a history of why each job ran. Records hold hashes, job names and who wrote them,
   never code.
6. **CircleCI parity**: modules and the other features GitHub Actions has. Skipping in the setup workflow is in 0.2.1.
7. **Replay against real CI history.** [`cigen replay`](/docs/replay/) assumes every run passed today; reading which runs
   actually passed from a CI provider's history would make its estimate closer to what CI did.

## Not planned

Runners or compute, Docker layer or dependency caches, build-artifact caches, test selection inside a job, test
analytics, flaky-test tracking, merge queues, local CI runners, or a CI platform.
