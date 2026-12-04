---
title: GitHub Actions vs CircleCI, from one cigen config
description:
  One cigen config generates both. What carries over, what stays provider-only, and what each can skip today. GitHub
  Actions skipping works, and CircleCI skipping doesn't yet.
alternative: GitHub Actions and CircleCI
alternativeUrl: https://docs.github.com/en/actions
published: 2026-12-04
checked: 2026-12-04
---

This page isn't a general review of two CI services. It's about choosing between them, or running both, when cigen
writes the config: what one cigen file gives you on each, and how far skipping works on each today. The short answer is
that GitHub Actions skipping works and CircleCI skipping doesn't run yet.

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

## What each provider can skip today

|                                | GitHub Actions                                                                                                                                   | CircleCI                                                                                         |
| ------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------ |
| Skip a job whose inputs passed | Yes                                                                                                                                              | Not yet: the setup job can't run end to end                                                      |
| How                            | Each job hashes its inputs, restores a pass marker from the Actions cache by exact key, and skips its remaining steps on a hit                   | A setup workflow hashes every job and continues the pipeline with only the jobs that need to run |
| Cost of a skipped job          | It still starts: runner, checkout, installing cigen, hashing. In cigen's own CI, a median 28 s over its last 74 skips, which bills as one minute | Planned: skipped jobs never start                                                                |
| Where passes are stored        | GitHub Actions cache                                                                                                                             | CircleCI cache (job status markers)                                                              |

On CircleCI the generated setup job runs a `cigen generate` form the CLI doesn't accept, on an image without cigen, so
the pipeline can't continue (STATUS known problem 13; [how skipping works](/docs/skipping/#on-circleci)). Generating
CircleCI config without skipping works.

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

- **GitHub Actions**, if you're on GitHub: cigen's skipping works there today, public repositories get standard hosted
  runners free, and pull request checks need no extra integration.
- **CircleCI**: a setup workflow can decide the whole pipeline before any job starts, so skipped jobs cost nothing once
  cigen's setup job runs. Until then, use CircleCI's own [path filtering](/compare/circleci-dynamic-config/) for
  skipping, with cigen generating the config.
- **Both**: moving from one to the other, or running both during a migration, with one config to maintain.

## What cigen can't do yet

CircleCI skipping can't run end to end (above), and parity with GitHub Actions comes after the GitHub work on the
[roadmap](/docs/roadmap/). On GitHub Actions a skipped job still takes a runner and a checkout until the planned planner
job exists. The release install step needs v0.2.0, which isn't out yet.
