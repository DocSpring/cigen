---
title: Strapi
description: Strapi's hand-maintained CI filter closed six gaps in five weeks. Replaying 691 commits, cigen ran the tests on all three gaps we found, from inputs less than half the filter's size.
project: strapi/strapi
repository: https://github.com/strapi/strapi
commit: 58c1cf7ef906c22edd4870009549a2cbbd2e4b73
studied: 2026-12-08
draft: false
---

Strapi is a headless CMS written in TypeScript, with a large monorepo and a busy `develop` branch. Its test workflow
decides which jobs to run from a hand-maintained list of path patterns, and the list is careful work: its entries carry
comments that explain their choices. Even so, between 28 October and 2 December 2026 strapi closed six gaps in it, and
the commit messages name each one.

We wrote a cigen config for the same workflow, without changing strapi, and replayed 691 commits of its history with
cigen's main branch, after 0.3.0.[^1] What we found:

- **cigen ran the skipped test on all three gaps we found.** All three are proven on strapi's own CI runs, two on pushes
  and one on a pull request, where a test job was skipped on a change to code it tests. The third is still open
  today.
- **We found no false skip in the replay.** Every job cigen skipped that strapi's final filters would run was on a
  workflow-only, docs-only or empty commit, or one whose setting had moved into the cigen config.
- **The inputs that replace the filter are 67 lines, against about 161 for strapi's gate,** and they sit next to the
  jobs they describe. `cigen explain` and `cigen unclaimed` check them before a miss, rather than after one.
- **The trade is more job runs.** cigen ran 6.9% more job instances than strapi's final filters would have. Most of
  that comes from one design choice, explained below, and it isn't a saving: on raw job runs, strapi's tight filters
  run less.

Strapi's filter is well maintained, and that's the point: a filter can't tell you what it misses. `explain` and `unclaimed`
can.

## How strapi decides what runs

Strapi's `tests.yml` is 1,218 lines. A `conditions` job runs
[dorny/paths-filter](https://github.com/dorny/paths-filter) over
[`.github/filters.yaml`](https://github.com/strapi/strapi/blob/58c1cf7ef9/.github/filters.yaml): 97 lines, nine lists
and 69 patterns. Twenty jobs read its outputs in 19 `if:` lines, and an aggregator job, `test_result`, is the one
required check. This is the backend list at the commit we studied:

```yaml title=".github/filters.yaml"
backend:
  # shared/ code (contracts, utils, constants) is imported by both server and admin code,
  # so it also sits in `frontend` below: `unit_front` runs only on frontend or global
  - 'packages/**/shared/**'
  - 'packages/**/server/**/*.(js|ts|json)'
  - 'packages/**/strapi-server.js'
  - 'packages/{utils,generators,cli,providers}/**'
  - 'packages/core/*/{lib,bin,ee,src}/**'
  # ... vitest and tsconfig files, the database package, test helpers and setup files
```

The backend unit tests then run only when that list matches, or the `global` one does:

```text
unit_back:
  if: needs.conditions.outputs.global == 'true' || needs.conditions.outputs.backend == 'true'
```

On top of that, eight jobs narrow their work again inside the job with `nx affected`. That makes two layers of change
detection to maintain together: `filters.yaml` decides whether a job runs, and `nx.json` declares target inputs that decide
what runs inside it.

A single required check that sums up every job is a good design. cigen's [`cigen_gate`](/docs/skipping/) is the same
idea.

## Six patches in five weeks

Fifteen commits changed `filters.yaml` between 8 October and 5 December. Some scope new test suites, and one narrows a
job. Six close a gap, judged from each diff:

| Commit                                                           | Date   | What it added, in the commit's words                                                     |
| ---------------------------------------------------------------- | ------ | ---------------------------------------------------------------------------------------- |
| [c27c4129da](https://github.com/strapi/strapi/commit/c27c4129da) | 28 Oct | "changes to shared test helpers skip the test jobs that use them"                        |
| [7247a7b629](https://github.com/strapi/strapi/commit/7247a7b629) | 28 Oct | "run every unit test when the shared unit test setup changes"                            |
| [d63a6fe9f2](https://github.com/strapi/strapi/commit/d63a6fe9f2) | 12 Nov | `packages/core/database/**` for the migration test, "because the upgrade runs that code" |
| [cd4f12aecb](https://github.com/strapi/strapi/commit/cd4f12aecb) | 23 Nov | "fixtures changes skip e2e"                                                              |
| [2bc1b92f46](https://github.com/strapi/strapi/commit/2bc1b92f46) | 25 Nov | "run backend and frontend jobs when shared code changes"                                 |
| [75c8bf1d9e](https://github.com/strapi/strapi/commit/75c8bf1d9e) | 2 Dec  | vitest configs and admin tsconfigs, which had existed since June or earlier              |

Dates are author dates in UTC. The `global` list still carries a comment: `# TODO: this needs a lot more in it`.

Each patch came after a commit the filter didn't catch. That's how a hand-maintained list learns: nobody knows every
dependency ahead of time, so the list grows after each miss. The replay puts a number on it. On 280 of the 550 commits
we compared, strapi's final filters would run a job that the filters of the day skipped. Not every one of those is a
bug that shipped, but each one is a job that would now run and then didn't.

## Three gaps

All three are proven on strapi's own CI runs, where a test job was skipped on a change to code it tests. Two are on
push runs:

- [dca43d8208](https://github.com/strapi/strapi/commit/dca43d8208) (17 Nov) changed
  `packages/core/upload/shared/contracts/ai-metadata-jobs.ts`. The admin's `SettingsPage.tsx` and
  `useAIMetadataJob.ts` import it, and `SettingsPage.test.tsx` tests them. `unit_front` was
  [skipped](https://github.com/strapi/strapi/actions/runs/44048564920/job/133923350387) while the API tests ran.
- [697573d88e](https://github.com/strapi/strapi/commit/697573d88e) (17 Nov) changed
  `packages/core/upload/shared/contracts/files.ts`, which server code imports (`admin-upload.ts`, `ai-metadata.ts`,
  `admin-file.test.ts`). `unit_back` was
  [skipped](https://github.com/strapi/strapi/actions/runs/44100740352/job/134103602083), and no API job ran.

Strapi closed both on 25 November, when [2bc1b92f46](https://github.com/strapi/strapi/commit/2bc1b92f46) added
`packages/**/shared/**` to the backend and frontend lists.

The third is still open. [c7947b2f83](https://github.com/strapi/strapi/commit/c7947b2f83) (3 Dec) changed only an
admin file, the content-type builder's `DataManager` reducer, and its test. A backend unit test,
`content-structure.test.ts`, imports that reducer when it runs. On the pull request's last run, `unit_back` was
[skipped](https://github.com/strapi/strapi/actions/runs/47111607920/job/144286120944) and the required
`aggregate_test_result` check passed; on the push run after the merge, the filter's own log says
[`Filter backend = false`](https://github.com/strapi/strapi/actions/runs/47156853662/job/144433440163). The backend
list at the commit we studied still doesn't cover admin source, and the gap was still open on 8 December.

In the replay, cigen ran `unit_front` on dca43d8208 and `unit_back` on 697573d88e and c7947b2f83.

## The same CI with cigen

In a cigen config each job lists what it reads, and cigen hashes those files into the job's key. A job skips when a
run with the same key already passed; the [`cigen_gate`](/docs/skipping/) job then reports that pass, so the required
check stays green without running the job again. Change any input and the job runs.

### Inputs, coarse by default

The trial config names inputs a whole package at a time unless there's a reason to narrow them. Input groups say a
shared rule once instead of in every list, and excludes say "everything except" without listing every directory. This
is the part of the config that replaces `filters.yaml` and the `if:` lines:

```yaml
# fragment
input_groups:
  # The packages with their tests, for the jobs that run them.
  packages:
    include: ['packages/**']
    exclude: ['**/*.md', '**/*.mdx']
  # The packages less their admin (browser) code, for the jobs that run server code.
  server_side:
    include: ['packages/**']
    exclude:
      [
        '**/*.md',
        '**/*.mdx',
        'packages/*/*/admin/**',
        'packages/core/admin/ee/admin/**',
        'packages/admin-test-utils/**',
      ]

jobs:
  unit_back:
    needs: [build]
    inputs:
      - '@server_side'
      - '/jest-preset.unit.js'
      - 'tests/setup/**'
      - 'tests/helpers/**'
      # Admin code the backend tests load at runtime, found by an import scan.
      - 'packages/core/content-type-builder/admin/src/components/DataManager/**'
      # ... six more admin paths
  unit_front:
    needs: [build]
    inputs: ['@packages', '/jest-preset.front.js', '/fileTransformer.js']
```

A `shared/` directory is inside its package, so every job that reads the package reads it, with no rule to add. That
is the gap two of strapi's six patches closed by hand.

Counting code lines only, without comments or blanks:

|               | Lines | Patterns | What it is                                                                               |
| ------------- | ----: | -------: | ---------------------------------------------------------------------------------------- |
| strapi's gate |  ~161 |       69 | `filters.yaml` (78), the `conditions` job (about 23), 19 `if:` lines, `test_result` (41) |
| cigen inputs  |    67 |       70 | input groups and each job's `inputs`                                                     |

The rest of the cigen config is the jobs themselves, which strapi has too. Strapi's runner is an expression
(`vars.TEST_RUNNER_NAME || 'ubuntu-latest'`), and the config states its platform with
[`runner_platform`](/docs/jobs/), so cigen can still hash and skip those jobs.

### Checking the inputs before a miss

- [`cigen explain <job>`](/docs/cli/) shows what a job's key covers: its inputs, the files cigen adds itself
  (lockfiles, toolchain pins, scripts a step names, local actions) and the jobs it needs. You can read a job's inputs
  and see whether they cover what it tests.
- [`cigen unclaimed`](/docs/cli/#cigen-unclaimed) lists the files git tracks that no job reads. On strapi, all 7,907
  tracked files are claimed, because the `pretty`, `lint` and `lint_oxlint` jobs read every file. Set those three
  aside and 259 files are unclaimed, 177 of them not Markdown: 71 website templates, 32 files in `.github/workflows`
  (which cigen replaces), 31 architecture models, 11 scripts in `.github/scripts`, and repository config files. That
  list answers "what does no test job read?", the question a filter can only answer after a miss.

### Where cigen skips more

Against strapi's final filters, cigen skipped these jobs more often (job instances run on 550 commits):

| Job                      |  cigen | strapi's final filters | Why                                                                      |
| ------------------------ | -----: | ---------------------: | ------------------------------------------------------------------------ |
| check-package-versions   |     82 |                    550 | strapi runs it on every push; cigen when a manifest or its check changes |
| e2e_ce and e2e_ee (each) |  4,950 |                  5,140 | docs-only and unrelated commits                                          |
| tests_next (three jobs)  | 10,950 |                 11,198 |                                                                          |
| build_compat             |    916 |                  1,100 | strapi runs it on every push                                             |
| docs_build               |    657 |                    774 | strapi's docs list includes every `package.json`                         |

Against running every job on every commit, cigen skipped 11.6% of the replay's 100,195 job runs. That's a smaller
share than on most projects, because strapi's jobs already narrow their work with `nx affected` inside the job.

## Where cigen runs more

Across the 550 commits, cigen ran 70,788 job instances, and strapi's final filters would have run 66,192 on the same
commits: 6.9% more. Against the filters as they stood at each commit, the figure is 16.8% (64,901 against 55,551),
because strapi widened its filters during the window. The extra runs come from three places:

- **The API test jobs, through the shared build.** Each of the six API jobs ran 696 more times. Strapi's API jobs
  depend on a `build` job that builds every package, and in cigen a job's key includes the keys of the jobs it needs.
  So an admin-only change reruns the build, and with it every job behind the build. Of the 79 extra commits per job,
  64 come only from that edge, and 15 from a broad `tests/**` input we could narrow. Whether a job should inherit its
  needs' whole keys is an open design question for cigen ([#392](https://github.com/DocSpring/cigen/issues/392)).
- **The migration test** ran 1,836 times against 196. Our input for it is all package source, since the upgrade test
  runs the built Strapi; strapi's list is migration and database code. That's a choice we made in the config, not a
  gap we measured.
- **The admin and server split.** `unit_front` ran 467 times against 227 and `unit_back` 1,407 against 1,272. That
  split is where all six of strapi's patches and all three gaps are, so coarse inputs cost runs exactly where the
  filter missed.

> **If each job builds for itself (a counterfactual).** We replayed the same 691 commits with `needs: [build]`
> removed from the six API jobs and `unit_back`, so each builds for itself. cigen then ran 65,913 job instances
> against 66,192 for strapi's final filters, 0.4% fewer, and 8.1% more than the filters of the day. The API jobs ran
> 5,184 times each against 5,268, and `unit_back` 1,212 against 1,272. All three gaps still ran. Two more commits
> skipped jobs that strapi's final filters run, [411f17bb88](https://github.com/strapi/strapi/commit/411f17bb88) and
> [0b839f98b1](https://github.com/strapi/strapi/commit/0b839f98b1): both change only admin and enterprise admin UI,
> and an import scan at each commit found no backend or API test that reads a changed file, so both are correct
> skips. The cost is the shared build: each of those jobs builds for itself, so fewer job runs here doesn't mean less
> compute. It shows where the main result's extra runs come from.

## Limits

- **cigen doesn't know your imports either.** It can't tell that admin code imports `shared/`. The coarse default,
  the whole package, is what catches it, and an input that's too narrow would miss it exactly as the filter did. The
  admin paths on `unit_back` are a hand-maintained list like strapi's, and a safer form is the whole `admin/src` of those
  three packages. `explain` and `unclaimed` make the inputs visible; they don't choose them for you.
- **Two steps still go through a small script.** Strapi's API and e2e jobs use its local composite actions as they
  are: cigen now reads the script such an action's step runs (unreleased, on main), and on 0.3.0 those jobs never skip
  ([#390](https://github.com/DocSpring/cigen/issues/390)). Two inline steps still need a script of their own: one
  passes a `${{ cond && '--workers=1' || '' }}` expression as an argument
  ([#467](https://github.com/DocSpring/cigen/issues/467)), and one a variable and a `$RUNNER_TEMP` path
  ([#430](https://github.com/DocSpring/cigen/issues/430)). Left as they are, they'd stop 14 of 145 job instances from
  ever skipping. `cigen validate` warns about jobs that can never skip, so a first-time user sees this before running
  anything.
- **`nx affected` became `nx run-many`.** A job that may skip has no reliable base commit to compare with, so the trial
  config runs each job's targets in full when it runs. You could still use `nx affected` inside the job; we didn't measure
  that.
- **It's a replay, not live CI.** `cigen replay` decides each job's run or skip from git history, assuming every run
  passed, on the first-parent history of one branch. Its per-commit hashes aren't exactly what CI would compute
  ([#403](https://github.com/DocSpring/cigen/issues/403)), so this page uses only its run and skip decisions. Strapi's
  side was computed from its filters and `if:` lines applied to each commit's diff.
- **We left two things out:** the SonarQube job, which needs coverage artifacts and Sonar secrets, and the test-report
  uploads in the e2e jobs.

## Try it on your repository

[`cigen replay`](/docs/replay/) runs the same estimate on your own history, with no CI, and
[`cigen unclaimed`](/docs/cli/#cigen-unclaimed) lists the files no job reads. Run `unclaimed` first: it's the quickest
way to find out what your filter would miss.

## Method

- **Strapi's config:** read at [58c1cf7ef9](https://github.com/strapi/strapi/tree/58c1cf7ef9)
  (5 December 2026). The filter history comes from the GitHub API, `filters.yaml`'s commits from 8 October to that
  commit.
- **The replay:** 691 first-parent commits on `develop`, from
  [5fcd743f49](https://github.com/strapi/strapi/commit/5fcd743f49) to 58c1cf7ef9 (17 September to 5 December 2026, 58
  of them merges), with strapi's own job structure, the build shared through `needs: [build]`. The comparison uses the
  550 non-merge commits after the first, which has no earlier pass to skip on.
- **Strapi's side:** for each commit, the jobs its `filters.yaml` and `if:` lines would run for that commit's diff,
  once with the final filters and once with the filters as they stood at the commit.
- **Image tags:** these figures assume image tags don't move. With the tags' real moves in the window (postgres:18 24
  times, the Playwright tags once), each figure changes by at most 0.1 point.
- **Correctness:** every job cigen skipped that the final filters would run was checked against the commit's file
  list: 468 commits, 376 of them only `check-package-versions`. Two that weren't obvious were checked by hand.

[^1]:
    The full replay ran on cigen's main branch at
    [c42ff16b](https://github.com/DocSpring/cigen/commit/c42ff16b), with strapi's composite actions as they are.
