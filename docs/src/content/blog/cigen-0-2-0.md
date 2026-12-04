---
title: cigen 0.2.0
description:
  The first release of the rebuilt cigen, which generates GitHub Actions workflows that skip jobs whose inputs already
  passed. What's in it, and what doesn't work yet.
published: 2026-12-04
---

cigen 0.2.0 is out. It's the first release since cigen was rebuilt as a CI compiler whose job is skipping work that
already passed: you write one strict config, cigen generates the GitHub Actions workflows, and a job whose inputs have
the same hash as a run that passed skips.

```sh
curl -fsSL https://cigen.dev/install.sh | sh
```

The script installs `cigen` and its two provider plugins after checking the release's SHA-256. Builds cover Linux
(x86_64 and arm64) and macOS (x86_64 and arm64), and the `docspringcom/cigen` Docker image has the same binaries.

To try it on a repository, give your coding agent this: "Set up cigen in this repository. Follow
https://cigen.dev/setup.md". The [guide](/docs/setup/) takes it from install to a report of what it converted.

## What skipping covers

Each job's hash covers the globs in its `inputs`, plus what cigen adds itself because people forget it: the job's own
definition, the commands and services it uses, every project file its steps name, every `package.json`, lockfiles and
toolchain pins, the hashes of the jobs it `needs`, and, for a GitHub matrix, the entry it's running
([derived inputs](/docs/inputs/#derived-inputs)). Getting this wrong in the unsafe direction is a false skip, a job that
skips when it should have run. We fixed [eight of them](/blog/eight-false-skips/) before this release, each with a test
that changes an input and checks that the job runs.

## What's new

- **Commands.** `cigen validate` lists every problem in a config, each with its file, key path and fix, and
  `--format json` prints them as data. `cigen explain <job>` shows what a job's hash covers and which files each input
  matched. `cigen expand` prints the whole config as one file. `cigen replay` estimates how many job runs cigen would
  have skipped over a project's git history, without running CI, and says what its model assumes
  ([replay](/docs/replay/)).
- **A strict config.** One schema in two layouts: a `cigen.yml`, or the same document split into files under `.cigen/`.
  An unknown key is an error that says what to write instead. Keys only one provider understands go in a `github:` or
  `circleci:` block and pass through untouched. JSON schemas for editors are in `schemas/v1/`.
- **Modules.** `rust`, `node` and `playwright` replace setup you'd paste into every job: installing the toolchain,
  caching, and the inputs that setup depends on ([modules](/docs/modules/)).
- **Docs for agents.** Every page on [cigen.dev](https://cigen.dev) is also served as Markdown, and `/llms-full.txt` has
  them all.

The full list is in the [changelog](https://github.com/DocSpring/cigen/blob/main/CHANGELOG.md).

## Upgrading from 0.1.0

The config format changed, so a 0.1.0 config needs editing: `cigen validate` lists everything to change, including
renamed keys (`requires` is now `needs`, `source_files` is now `inputs`). Job hashes cover more than before and globs
now follow gitignore's rules, so every job with `inputs` runs once on its first push after upgrading, then skips again.

## What doesn't work yet

- A skipped job still starts a runner: it checks out, installs cigen and hashes before it skips. In cigen's own CI that
  takes a median of 28 seconds, which GitHub bills as a minute. A planner job that decides before any job starts is next
  on the [roadmap](/docs/roadmap/).
- CircleCI config generates, but CircleCI jobs don't skip yet.
- A floating version (`stable`, `rust:latest`, Node `22`) is hashed by its name, so a job keeps skipping after a new
  release of it ships, until its inputs change. Pin exact versions for now; resolving them is the fix
  ([#46](https://github.com/DocSpring/cigen/issues/46)).
- Passes live in the GitHub Actions cache, so they're scoped by branch and evicted after 7 days unused.

If you try it on a project and something breaks, or it skips a job it shouldn't, please
[open an issue](https://github.com/DocSpring/cigen/issues/new/choose).
