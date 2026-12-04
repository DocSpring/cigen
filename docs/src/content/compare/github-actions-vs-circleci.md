---
title: GitHub Actions vs CircleCI, from one cigen config
description:
  One cigen config generates both. What carries over, what stays provider-only, and what each can skip. GitHub Actions
  skipping is in 0.2.0, and CircleCI skipping comes in 0.2.1.
alternative: GitHub Actions and CircleCI
alternativeUrl: https://docs.github.com/en/actions
published: 2026-12-04
checked: 2026-12-04
---

This page isn't a general review of two CI services. It's about choosing between them, or running both, when cigen
writes the config: what one cigen file gives you on each, and how far skipping works on each. The short answer is that
GitHub Actions skipping is in the 0.2.0 release, and CircleCI skipping works on `main` and comes in 0.2.1.

## One config, two providers

`provider: [github, circleci]` generates both from one file. Jobs, steps, `needs`, `inputs`, commands, services and
modules are written once. Anything only one provider understands goes in that provider's block, and cigen passes it
through unchanged ([providers](/docs/providers/)):

```yaml
# cigen.yml
provider: [github, circleci]
workflows:
  ci:
    jobs:
      test:
        image: rust:1.90
        inputs: ['src/**', 'Cargo.toml', 'Cargo.lock']
        steps:
          - run: cargo test
        github:
          timeout-minutes: 20
        circleci:
          resource_class: large
```

That writes `.github/workflows/ci.yml` for GitHub Actions, and `.circleci/config.yml` (a setup workflow) plus
`.circleci/main.yml` (the jobs) for CircleCI. A key that belongs to the other provider, written at the job's top level,
is an error that says which block to move it to. A step one provider can't run, such as CircleCI's `restore_cache` in a
GitHub workflow, fails generation and names the job and step.

## What each provider can skip

|                                | GitHub Actions                                                                                                                                   | CircleCI                                                                                         |
| ------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------ |
| Skip a job whose inputs passed | Yes                                                                                                                                              | From 0.2.1 (unreleased, on `main`); not in 0.2.0                                                 |
| How                            | Each job hashes its inputs, restores a pass marker from the Actions cache by exact key, and skips its remaining steps on a hit                   | A setup workflow hashes every job and continues the pipeline with only the jobs that need to run |
| Cost of a skipped job          | It still starts: runner, checkout, install, hashing (a median 28 s in cigen's CI, billed as one minute). From 0.2.1, `skip: planner` avoids this | Nothing: skipped jobs never start. One setup job per pipeline hashes every job                   |
| Where passes are stored        | GitHub Actions cache                                                                                                                             | CircleCI cache (pass markers, keyed by branch)                                                   |

From 0.2.1, on CircleCI, a setup job installs cigen, looks up each job's pass and continues the pipeline without the
jobs that already passed, and `cigen_gate` stands for them in branch protection
([how skipping works](/docs/skipping/#on-circleci)). In 0.2.0 the setup job can't run end to end, so CircleCI jobs don't
skip.

## How the caches differ

cigen's pass records live in each provider's cache, so the cache rules decide how long a pass counts:

- **GitHub Actions**: entries not accessed for 7 days are removed, a repository gets 10 GB by default, and a run can
  restore caches from its own branch or the default branch, not from sibling branches. Entries are immutable
  ([dependency caching](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching)).
- **CircleCI**: caches are kept for up to 15 days (configurable down to 1), are immutable once written, have no size
  limit, and are shared across branches unless the key includes the branch
  ([caching](https://circleci.com/docs/guides/optimize/caching/)).

So on GitHub, a pass recorded on a feature branch doesn't help a sibling branch, and one on `main` helps every branch.

## Where each provider is the better choice

- **GitHub Actions**, if you're on GitHub: cigen's skipping is in the current release, public repositories get standard
  hosted runners free, and pull request checks need no extra integration.
- **CircleCI**: a setup workflow decides the whole pipeline before any job starts, so a skipped job costs nothing. That
  comes in 0.2.1; on 0.2.0, use CircleCI's own [path filtering](/compare/circleci-dynamic-config/) for skipping, with
  cigen generating the config.
- **Both**: moving from one to the other, or running both during a migration, with one config to maintain.

## What cigen can't do yet

CircleCI skipping isn't released yet (0.2.1). When it is, some jobs always run (one that uses `<< pipeline.id >>` or an
unlisted orb, and a few other uses), and anyone who can push can write a pass that `main` trusts, since CircleCI's cache
is shared by every branch ([limits](/docs/skipping/#on-circleci)). Modules and other parity with GitHub Actions come
after the GitHub work on the [roadmap](/docs/roadmap/). On GitHub Actions a skipped job still takes a runner and a
checkout, unless its workflow uses the [planner](/docs/skipping/#the-planner) (`skip: planner`, from 0.2.1, unreleased,
on `main`).
