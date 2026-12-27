---
title: cigen vs Earthly and EarthBuild
description:
  Earthly's company stopped maintaining it in 2025, and the community fork EarthBuild carries it on. Where its auto-skip
  stands now, and how cigen's skipping differs.
alternative: Earthly (now the EarthBuild fork)
alternativeUrl: https://github.com/EarthBuild/earthbuild
published: 2026-12-04
checked: 2026-12-04
---

[Earthly](https://github.com/earthly/earthly) is a build tool: targets in an `Earthfile`, with a syntax like a
Dockerfile plus a Makefile, run in containers on BuildKit, so a build runs the same on a laptop and in CI. It had a
feature close to cigen's core idea, auto-skip, which skipped a whole target when nothing it depended on had changed. The
project's situation changed in 2025, so this page starts there.

## Where Earthly stands

Earthly Technologies has ended active maintenance of the open-source project and shut down Earthly Cloud, Satellites
included, on 16 July 2025. The source stays available under its license, and the company now builds a different product
([Earthly README](https://github.com/earthly/earthly),
[announcement](https://earthly.dev/blog/shutting-down-earthfiles-cloud/)). Its last release is v0.8.16, from that day.

A community fork, [EarthBuild](https://github.com/EarthBuild/earthbuild), carries the project on. Its latest release is
v0.8.20 (26 November 2026). The binary is `earth`, `EARTHLY_*` variables become `EARTH_*`, and every feature that
depended on Earthly's cloud has been removed. Earthfile syntax is largely unchanged
([migrating from Earthly](https://docs.earthbuild.dev/migrating-from-earthly)).

## What auto-skip did, and what's left of it

Auto-skip walked a target's whole graph, hashed the graph's values and files into one key, and skipped the entire target
when that key had run before. It was all or nothing, and unlike layer caching it could skip `RUN --no-cache` and
`RUN --push` commands. Its shared store was a database in Earthly Cloud, so using it across CI machines needed an
Earthly Cloud account ([introducing auto-skip](https://earthly.dev/blog/auto-skip/)).

In EarthBuild, auto-skip is deprecated: the cloud backend is gone, and only the local database (`--auto-skip-db-path`)
still works ([migrating from Earthly](https://docs.earthbuild.dev/migrating-from-earthly)). Layer caching through
BuildKit remains, with remote cache flags such as `--remote-cache`.

## Where EarthBuild is the better choice

- It's a build tool. Each target runs in a container from a definition you can run locally, which cigen doesn't attempt:
  cigen generates CI config and decides whether jobs run.
- BuildKit's layer cache reuses the unchanged steps of a target that does run. cigen caches nothing inside a job that
  runs: it saves only the files a job lists in [`artifacts:`](/docs/skipping/#handing-outputs-on-with-artifacts), so
  the jobs after it can run while it skips.
- It works with any CI that can run a container, Buildkite and GitLab included. cigen generates GitHub Actions and
  CircleCI config only.

## Where cigen fits better

- Skipping whole units of work across machines is cigen's main job, and it doesn't need a hosted service: pass records
  go in the CI provider's own cache. With Earthly Cloud gone, EarthBuild's auto-skip only remembers what ran on one
  machine.
- cigen works with the commands your jobs already run. Adopting EarthBuild means writing Earthfiles.
- cigen derives inputs people forget, such as the scripts a step names, lockfiles and toolchain pins, and the jobs a job
  needs ([derived inputs](/docs/inputs/)).

## Using both

A CI job can run `earth +test`. cigen skips the job when its inputs already passed; when they didn't, EarthBuild's layer
cache speeds up the parts of the target that didn't change.

## When to pick which

- **EarthBuild**: reproducible, containerised builds you can run locally, on any CI, with a community-maintained tool.
- **cigen**: skipping CI jobs whose inputs passed, on GitHub Actions, without moving your build into a new format.

## What cigen can't do yet

cigen is being rebuilt in the open. On GitHub Actions a skipped job still takes a runner and a checkout, unless its workflow uses the [planner](/docs/skipping/#the-planner) (`skip: planner`, from 0.2.1). Pass records live in the GitHub Actions cache: scoped by branch and expired after 7 days
unused. See the [roadmap](/docs/roadmap/).
