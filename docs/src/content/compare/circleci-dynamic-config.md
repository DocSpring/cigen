---
title: cigen vs CircleCI dynamic config and path filtering
description:
  CircleCI's setup workflows and path-filtering orb pick the work a change needs at runtime. cigen builds on setup
  workflows to skip jobs that passed, from its next release, 0.2.1.
alternative: CircleCI dynamic config (`path-filtering` orb)
alternativeUrl: https://circleci.com/docs/guides/orchestrate/dynamic-config/
published: 2026-12-04
checked: 2026-12-04
---

CircleCI's dynamic configuration lets a small "setup" workflow decide what the rest of the pipeline runs. Its
path-filtering orb is the common way to use it: map changed paths to pipeline parameters, and continue with only the
work those parameters switch on. cigen's CircleCI provider is built on the same mechanism. Its skipping works on `main`
and comes in 0.2.1; the 0.2.0 release can't skip CircleCI jobs.

## What CircleCI does

A config with `setup: true` runs first. Its jobs get a `CIRCLE_CONTINUATION_KEY` and continue the pipeline with another
configuration once. Continuation has to happen within six hours of the pipeline starting, a pipeline can be continued
only once, and rerunning the workflow fails, so you start a new pipeline instead
([Dynamic configuration overview](https://circleci.com/docs/guides/orchestrate/dynamic-config/)).

The [path-filtering orb](https://github.com/CircleCI-Public/path-filtering-orb) (v3.0.0) diffs the commit against its
merge-base with `base-revision` (default `main`), matches the changed files against regular expressions in `mapping`,
sets the matching pipeline parameters, and continues with `.circleci/continue_config.yml`. When the commit is on the
base branch itself, `same-base-run` (default true) compares it with the previous commit
([`filter` job](https://github.com/CircleCI-Public/path-filtering-orb/blob/main/src/jobs/filter.yml)).

## Where CircleCI's tools are the better choice

- They're released and maintained by CircleCI. cigen's CircleCI skipping isn't in a release until 0.2.1 (below).
- Nothing extra to install: an orb and a mapping.
- Parameters can switch whole workflows on and off, which suits monorepos with one workflow per project.

## Where cigen's approach differs

The orb answers "which paths changed since the merge-base, or since the previous commit on `main`?" The same gaps as any
path filter follow:

- On `main`, a commit is compared with the one before it. If the previous pipeline failed and the next commit touches
  other paths, the failed work isn't run again.
- The mapping lists the paths someone thought of. A change to a script, a lockfile or the CI config that isn't in the
  mapping switches nothing on.

cigen's setup workflow hashes each job's inputs, looks up which hashes already passed (on the pipeline's branch, then
`main`), and continues with only the jobs that still need to run. A job keeps running until its exact inputs pass
once, whichever paths the next commit touches. `cigen_gate` stands for the skipped jobs as the one required check
([how it works](/docs/skipping/#on-circleci)).

## What cigen can't do yet

- It isn't released: CircleCI skipping comes in 0.2.1. In 0.2.0 the setup job can't run end to end, so use cigen to
  generate CircleCI config without skipping, or use the path-filtering orb.
- Some jobs always run, and so does every job that needs one: a job that uses `<< pipeline.id >>`,
  `<< pipeline.number >>` or an unlisted orb, and a few other uses ([limits](/docs/skipping/#on-circleci)). From 0.2.1
  (unreleased, on `main`), other pipeline values are hashed per value.
- Passes are keyed by branch, and `main` trusts only its own, but CircleCI's cache is shared by every branch, so anyone
  who can push can write a pass that `main` will trust.
- It can't switch whole workflows on and off by parameter, as the orb can. Modules and other parity with GitHub Actions
  are on the [roadmap](/docs/roadmap/).

## When to pick which

- **The path-filtering orb**: CircleCI projects that need to skip work today, especially monorepos with a workflow per
  project.
- **cigen**: GitHub Actions today, and CircleCI from 0.2.1, for skipping by what passed rather than by what changed.
