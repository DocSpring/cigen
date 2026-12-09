---
title: Roadmap
description: What's planned for cigen, in order.
---

cigen is the fast-CI compiler that does the best practices for you: much less config for complex CI, fast defaults in
every generated job, a linter for what your CI is missing, and skipping work that already passed. This page lists what's
planned, in order. What's released is on the other pages.

## In order

1. **Complex projects' CI, generated.** Convert real, complex pipelines to cigen and close each gap with a general
   feature: DocSpring's own CircleCI pipeline first, then large public projects (monorepos, matrices, several
   languages), measuring the config saved alongside the minutes. One such feature so far:
   [job templates](/docs/jobs/#templates) (`templates:` and `extends:`), for settings several jobs share.
2. **More modules.** Packaged setups that each add the inputs they know about. `rust`, `node` and `playwright` are in
   0.2.0, and [`services`](/docs/modules/#the-services-module) (Postgres, Redis, MySQL),
   [`ruby`](/docs/modules/#the-ruby-module) and [`kache`](/docs/modules/#the-kache-module) are in 0.2.1. kache can also
   share compiles through an S3-compatible remote. [`python`](/docs/modules/#the-python-module) and
   [`go`](/docs/modules/#the-go-module) are on main, unreleased.
   Next: Docker builds and release matrices.
3. **Fast defaults.** Every generated job gets an efficient checkout: the smallest fetch it needs (shallow, partial or
   sparse where its inputs allow). On self-hosted runners, a module and a guide set up a local clone that a job fetches
   only the missing commits into, in place of a full checkout. The modules' caches get reviewed against current best
   practice.
4. **`cigen analyze`**, a best-practices linter for CI. It will read any repository's CI, with cigen or without, and
   list the optimisations it's missing as JSON a coding agent applies itself, from a community rule set kept as files in
   this repository, with a contribution guide. A scheduled CI job can update cigen and report new suggestions as the
   rules grow.

## Also planned

- **The planner for GitHub Actions.** [`skip: planner`](/docs/skipping/#the-planner) is in 0.2.1: one job hashes every
  job and looks each up before any starts, jobs that already passed never start a runner, and `cigen_gate` is the one
  required check. Next: planning each entry of a GitHub matrix job, and, under a merge queue, `main` reusing the results
  of the merge group it just tested instead of running those jobs again.
- **Pluggable pass-record stores.** The GitHub Actions cache by default, and from 0.2.1 any store that speaks cigen's
  HTTP pass-record protocol, for a GitHub workflow with `skip: planner`
  ([an HTTP pass store](/docs/skipping/#an-http-pass-store)). Also built: an
  [S3-compatible bucket](/docs/skipping/#an-s3-or-r2-bucket) (AWS S3, Cloudflare R2, MinIO), and the HTTP store for
  CircleCI pipelines. Next: self-hosted stores such as Redis. If a store can't be reached,
  everything runs.
- **Agent tools.** [`cigen plan`](/docs/cli/#locally), run locally, previews what the GitHub planner does with each job,
  and why; it's in 0.2.1. Next: the same preview reading a pass store you can reach from your machine, so it can say
  which jobs passed before. (The [JSON schemas](/docs/configuration/#json-schemas),
  [`cigen validate`](/docs/cli/#cigen-validate) with errors as JSON, [`cigen explain`](/docs/cli/#cigen-explain), which
  shows what a job's hash covers, and [`cigen expand`](/docs/cli/#cigen-expand), which prints the whole config as one
  file, are already built.)
- **Hosted pass records on VisualCI.** A free account, signed in with GitHub, with records visible across branches, no
  7-day eviction, batch lookup, and a history of why each job ran. Records hold hashes, job names and who wrote them,
  never code.
- **CircleCI parity**: modules and the other features GitHub Actions has. Skipping in the setup workflow is in 0.2.1.
  A workflow's `triggers:` (schedules included), the `playwright` module and the HTTP pass store work on CircleCI.
- **Replay against real CI history.** [`cigen replay`](/docs/replay/) assumes every run passed today; reading which runs
  actually passed from a CI provider's history would make its estimate closer to what CI did.

Skipping correctness isn't a roadmap item: it's a standing rule. Every change to hashing or skipping comes with a test
that changes an input and checks the job runs.

## Not planned

Runners or compute (cigen configures self-hosted runners' checkouts, but doesn't run machines), a cache service of its
own (modules configure existing caches), test selection inside a job, test analytics, flaky-test tracking, merge queues,
local CI runners, or a CI platform.
