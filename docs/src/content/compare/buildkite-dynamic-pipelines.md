---
title: cigen vs Buildkite dynamic pipelines and if_changed
description:
  Buildkite generates steps at runtime and skips steps when no matching files changed. cigen skips a job when its exact
  inputs already passed. How they differ, and what cigen can't do on Buildkite.
alternative: Buildkite (dynamic pipelines, `if_changed`)
alternativeUrl: https://buildkite.com/docs/pipelines/configure/dynamic-pipelines
published: 2026-12-04
checked: 2026-12-04
---

[Buildkite](https://buildkite.com) is a CI service whose agents run on your own machines or on Buildkite's hosted
infrastructure ([agent](https://buildkite.com/docs/agent)). It has two features that overlap with cigen: dynamic
pipelines, where a script writes the steps while the build runs, and `if_changed`, which skips a step when none of its
files changed. cigen doesn't generate Buildkite pipelines, so this page is about the approach, and about when
Buildkite's own tools are the right answer.

## What Buildkite does

A dynamic pipeline starts with one step that runs a generator script and pipes its YAML or JSON into
`buildkite-agent pipeline upload`, which inserts the new steps into the running build right after that step. The script
can be in any language and can use changed files, earlier results or anything else it can read at build time. An upload
can replace pending steps (`--replace`), and the default limits are 500 jobs per upload and 4,000 jobs per build
([dynamic pipelines](https://buildkite.com/docs/pipelines/configure/dynamic-pipelines)).

`if_changed` needs no script. The agent applies it during `pipeline upload`: it diffs against a merge base (the pull
request's base branch, else the pipeline's default branch, else `origin/main`, unless you set `BUILDKITE_GIT_DIFF_BASE`)
and skips a step whose glob patterns match no changed file. If the diff fails, for example in a shallow clone without
the base branch, the agent turns `if_changed` off and runs every step
([using `if_changed`](https://buildkite.com/docs/pipelines/configure/dynamic-pipelines/if-changed)).

The official
[monorepo-diff plugin](https://buildkite.com/resources/plugins/buildkite-plugins/monorepo-diff-buildkite-plugin/) does
the same job from a list of watched paths, triggering pipelines or running steps. By default it diffs with
`git diff --name-only HEAD~1`.

## Where Buildkite is the better choice

- It runs your builds. cigen generates CI config for GitHub Actions and CircleCI and doesn't generate Buildkite
  pipelines, so on Buildkite these features are what you have.
- A generator script can decide anything: shard a test suite, pick steps from an earlier result, build a pipeline per
  package. cigen's config is fixed at generation time and decides only whether each job runs.
- `if_changed` is built into the agent, has a defined fallback (run everything when it can't diff), and needs no storage
  for pass records.
- Self-hosted agents can keep their disks, so build caches can survive between builds without a cache service.

## Where cigen's approach differs

`if_changed` and monorepo-diff answer "which files changed against a base?" That leaves the same gaps as any path
filter:

- On the default branch, monorepo-diff compares with `HEAD~1`, and `if_changed` falls back to the default branch itself
  as its base (the docs don't say what a default-branch build skips). Either way, if the previous build failed and the
  next commit touches other files, nothing makes the failed step run again.
- The patterns list the files someone thought of. A change to a script a step runs, the lockfile or the toolchain pin
  that isn't in the list skips the step.

cigen hashes each job's inputs, including ones it derives (the scripts its steps name, lockfiles, toolchain pins, the
jobs it needs; see [derived inputs](/docs/inputs/)), and skips only when that exact hash has passed before. A job that
failed keeps running until its inputs pass, whatever the next commit touches.

## When to pick which

- **Buildkite with `if_changed`**: you're on Buildkite, your steps map cleanly to directories, and the fallback of
  running everything is acceptable.
- **A Buildkite generator script**: you need logic a static config can't express. You can hash inputs and look up
  earlier passes in that script yourself; you'd be writing the part cigen does, without its tests.
- **cigen**: GitHub Actions today and CircleCI from 0.2.1, when skipping should follow what passed rather than what
  changed.

## What cigen can't do yet

cigen has no Buildkite provider, and none is on the [roadmap](/docs/roadmap/). On GitHub Actions a skipped job still takes a runner and a checkout, unless its workflow uses the [planner](/docs/skipping/#the-planner) (`skip: planner`, from 0.2.1, unreleased, on `main`), and pass records live in the GitHub Actions cache:
scoped by branch and expired after 7 days unused.
