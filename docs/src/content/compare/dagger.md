---
title: cigen vs Dagger
description:
  Dagger runs CI as code in containers and caches every operation in its engine. cigen generates GitHub Actions and
  CircleCI config that skips jobs that passed. How they differ.
alternative: Dagger
alternativeUrl: https://docs.dagger.io/getting-started/introduction
published: 2026-12-04
checked: 2026-12-04
---

[Dagger](https://dagger.io) runs builds and checks as functions in containers, written in Go, TypeScript, Python, Java
or Dagger's own DSL, on an engine that caches each operation. Its docs call it "third-generation CI, after Jenkins and
GitHub Actions", and its current docs are for 1.0, in beta
([introduction](https://docs.dagger.io/getting-started/introduction)). cigen sits on the other side of that line: it
writes config for GitHub Actions and CircleCI and decides which jobs need to run.

## What Dagger does

A Dagger workspace installs modules (Go, Vitest, Playwright, ESLint, Helm and others) that provide checks, and
`dagger check` runs them locally or in CI ([modules](https://docs.dagger.io/reference/modules)). The engine computes
results lazily as a graph of sandboxed functions and caches operations by default, so work whose inputs haven't changed
is reused.

There are two ways to run it on every push:

- **Cloud Checks** run your checks on Dagger's Cloud Engines when a push or pull request happens, with no CI workflow
  file. The project has to be on GitHub, GitLab.com or Entire ([Cloud Checks](https://docs.dagger.io/cloud-checks)).
  Dagger Cloud is a paid service ([pricing](https://dagger.io/pricing)).
- **Self-hosted**: your CI runs `dagger check` against an engine you operate. The cache lives on the engine's disk, and
  the docs warn against engines on ephemeral machines, because each new machine starts with an empty cache
  ([self-hosting](https://docs.dagger.io/self-hosting)).

## Where Dagger is the better choice

- The pipeline is code you can run on a laptop exactly as CI runs it. cigen's jobs are steps in generated YAML.
- Caching is per operation, not per job, so a check that does run still reuses every unchanged step inside it, and
  outputs (images, build artifacts) are reused, not just the fact that something passed.
- Cloud Checks remove the CI workflow and the runners altogether.
- It ships modules for common languages and tools. cigen has three modules today: `rust`, `node` and `playwright`.

## Where cigen fits better

- No new runtime. cigen's output is ordinary GitHub Actions or CircleCI config, running on the runners you already have.
  Moving to Dagger means rewriting the pipeline as Dagger modules and running its engine, or paying for its cloud.
- Skipping needs no persistent machine. cigen's pass records live in the CI provider's cache, so ephemeral runners skip
  as well as long-lived ones. A Dagger engine on an ephemeral runner starts cold unless you add a persistent engine or
  Dagger Cloud.
- A skipped cigen job doesn't do its work at all. In cigen's own CI, a skipped job took a median 28 seconds over its
  last 74 skips, mostly pulling the job's container image; hashing and the cache lookup took about a second each.

## Using both

A cigen job can run `dagger check`. cigen skips the job when its inputs passed. When they didn't, a Dagger engine with a
warm cache reuses whatever it can.

## When to pick which

- **Dagger**: you want pipelines as code that run the same locally and in CI, with fine-grained caching, and you can run
  a persistent engine or use Dagger Cloud.
- **cigen**: you want to keep GitHub Actions (or CircleCI) and its runners, and skip the jobs whose inputs already
  passed.

## What cigen can't do yet

cigen is being rebuilt in the open. On GitHub Actions a skipped job still takes a runner and a checkout, unless its workflow uses the [planner](/docs/skipping/#the-planner) (`skip: planner`, from 0.2.1, unreleased, on `main`). Pass records live in the GitHub Actions cache: scoped by branch and expired after 7 days
unused. See the [roadmap](/docs/roadmap/).
