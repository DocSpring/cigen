---
title: Vendure
description:
  Vendure's CI doesn't run its dashboard browser tests when only core changes, though they run against core. cigen ran
  them on 62 such commits, and still used about 17% fewer job-minutes.
project: vendurehq/vendure
repository: https://github.com/vendurehq/vendure
commit: be5496848310c87dfd7fcdd10332d18879814a30
studied: 2026-12-10
draft: false
---

Vendure is an open-source headless commerce platform in TypeScript: a NestJS and GraphQL server in `packages/core`, a
React admin dashboard in `packages/dashboard`, and 17 plugin and tooling packages around them, in one monorepo. Its
`Build & Test` workflow already skips work: a script reads the commit's changed files and sets two flags, one for any
package and one for the dashboard, and each job runs only when its flag is set.

We wrote a cigen config for the same workflow, without changing Vendure, and with cigen 0.4.0 replayed 303 commits of
its history and ran the generated workflow on a public fork. What we found:

- **The dashboard's browser tests run on the core changes they depend on.** Vendure's dashboard e2e tests start a real
  Vendure server built from the commit's core, but its gate runs them only when a dashboard or workflow file changes.
  Over the 303 commits, cigen ran them on 71 commits where Vendure's gate skipped them, 62 of them changes to core: 284
  shard runs that test sessions, administrators and the GraphQL module the dashboard signs in through.
- **About 17% fewer job-minutes than Vendure's own gate,** and 12% fewer job runs, from splitting each database's e2e
  job by what its tests import. The estimate ranges from 4% to 22%, and it includes the extra dashboard runs.
- **One config in place of a workflow, a reusable workflow and the change-detection script,** with what each job reads
  written next to it. Fifteen action refs in two workflow files become two in the cigen config.
- **It runs on GitHub Actions.** On the fork, every generated job passed (after fixing one flaky Vendure test), and a
  commit that changed one plugin's test ran 19 of the 37 jobs. No job it skipped reads that plugin.

We found no false skip: no job cigen skipped had a changed file it reads.

## How Vendure decides what runs

Vendure's gate has two layers. The push trigger has a `paths:` filter (`packages/**`, `package.json`, `bun.lock` and
`bunfig.toml`), so a commit outside those starts no run at all. When a run starts, a `detect-changes` job runs
[`detect-changes.sh`](https://github.com/vendurehq/vendure/blob/be5496848/.github/workflows/scripts/detect-changes.sh),
which diffs the commit against its base and sets two flags:

```sh
if grep -qE '^(packages/|package\.json|bun\.lock|bunfig\.toml|\.github/(workflows|actions)/)' <<< "$changed"; then
    packages=true
...
if grep -qE '^(packages/dashboard/|\.github/(workflows|actions)/)' <<< "$changed"; then
    dashboard=true
```

The build, codegen, unit tests and the e2e suite on four databases run when `packages` is set; the dashboard's lint,
i18n check and e2e tests run when `dashboard` is set. An `all-passed` job collects the results. The script has a
174-line test file of its own, and it's careful work: on most commits it starts what needs to run and nothing else.

Two flags are coarse in both directions, though. Any package change runs every e2e job, including core's suite when only
a plugin changed. And the dashboard flag looks only at the dashboard's own files and the workflows, while the
dashboard's e2e tests run through core.

## The tests the gate leaves out

The dashboard's e2e suite is Playwright, in four shards. Its
[global setup](https://github.com/vendurehq/vendure/blob/be5496848/packages/dashboard/e2e/global-setup.ts) imports
`@vendure/core` and `@vendure/testing` and starts a Vendure server with `createTestEnvironment`, built from the commit
under test, and the tests drive the dashboard against it: signing in and out, expired sessions, products, orders. A
change to core changes the server those tests run against. Vendure's gate runs them only if a dashboard or workflow file
changes too.

[9596ae26e5](https://github.com/vendurehq/vendure/commit/9596ae26e5), "fix(core): end the session a password reset was
sent from" (7 December 2026), changed `administrator.service.ts`, `session.service.ts` and `user.service.ts` in core,
with a new core e2e test. No dashboard file changed. On
[Vendure's run for that commit](https://github.com/vendurehq/vendure/actions/runs/47794696374), the build, unit tests
and every e2e job ran, and the four dashboard e2e shards were skipped. The dashboard's
[login tests](https://github.com/vendurehq/vendure/blob/be5496848/packages/dashboard/e2e/tests/auth/login.spec.ts) sign
in, sign out, handle an expired session token and sign in the next administrator after a logout, all through the session
and administrator services that commit changed.

Two more of the same kind:

- [b60196da45](https://github.com/vendurehq/vendure/commit/b60196da45) (25 November) changed how `session.service.ts`
  caches the active order across transactions.
- [bf32b9f69b](https://github.com/vendurehq/vendure/commit/bf32b9f69b) (22 October), a security fix, added CSRF
  prevention to core's GraphQL module setup (`configure-graphql-module.ts`) and `vendure-config.ts`. Every request the
  dashboard makes goes through that module.

Vendure's gate skipped the dashboard e2e tests on all three. In the cigen config the dashboard e2e job reads the
dashboard and what core's e2e reads, so it ran on all three.

None of these commits is known to have broken a dashboard test. In the window, Vendure's dashboard e2e tests failed,
other than flakes, only once, and that was a problem in a dashboard test. What the gate misses is coverage: tests of
core code that don't run when only that core code changes.

Across the window, that's 71 commits where cigen ran the dashboard e2e tests and Vendure's gate didn't, 62 of them
changes to core, for 284 shard runs and about 1,120 job-minutes. cigen also ran the dashboard's lint and i18n checks on
10 commits that changed only `bun.lock` or `bunfig.toml`, which the dashboard flag doesn't look at.

## The same CI with cigen

The cigen config names what each job reads. Four groups cover the workflow:

```yaml
# fragment
input_groups:
  # Root files every install, build or test reads.
  root:
    [
      '/package.json',
      '/bun.lock',
      '/bunfig.toml',
      '/lerna.json',
      '/tsconfig.json',
      '/vitest.shared.mts',
    ]
  # Every package, less docs.
  packages:
    include: ['packages/**']
    exclude: ['**/*.md', '**/*.mdx']
  # What core's e2e imports: core, common, testing and the shared e2e harness.
  core_e2e:
    include:
      [
        'packages/core/**',
        'packages/common/**',
        'packages/testing/**',
        'e2e-common/**',
      ]
    exclude: ['**/*.md']
  dashboard:
    include: ['packages/dashboard/**']
    exclude: ['**/*.md', '**/*.mdx']
```

The dashboard e2e job reads the dashboard and the core it runs against (its `vendure` template adds the root files):

```yaml
# fragment
dashboard_e2e:
  extends: vendure
  inputs: ['@dashboard', '@core_e2e']
  github: { runs-on: ubuntu-24.04 }
  env: { CI: 'true' }
  matrix:
    shard: [1, 2, 3, 4]
  steps:
    - setup
    - name: Build
      run: bunx lerna run ci --scope @vendure/testing --include-dependencies
    - name: Install Playwright browsers
      run: bunx playwright install chromium chromium-headless-shell
      working-directory: packages/dashboard
    - name: Install Playwright system deps
      run: bunx playwright install-deps chromium
      working-directory: packages/dashboard
    - name: Dashboard e2e tests
      run: bun run e2e:pw -- --shard=${{ matrix.shard }}/4
      working-directory: packages/dashboard
```

The one structural change is to the e2e suite. Vendure runs it as one job per database (SQL.js, MariaDB, MySQL and
Postgres, each on Node 20, 22 and 24) that tests every package. The cigen config splits each into two jobs that run the
same tests: core's e2e, which reads `@core_e2e`, and every other package's e2e, which reads all of them. A change to a
plugin now runs the plugin tests and skips core's suite, the larger part of each job.

The config is 273 lines, 238 of code. It replaces three files: `build_and_test.yml` (352 lines), `codegen.yml` (28
lines, a reusable workflow that only `Build & Test` calls) and `detect-changes.sh` (38 lines), along with the script's
174-line test. Those three files hold 375 lines of code, against the config's 238. Vendure's composite setup action
stays, because its other workflows use it.

The two workflow files have 15 action refs that someone updates by hand, leaving out SonarQube's, which the cigen config
leaves out too. The cigen config has two, `setup-node` and `setup-bun`, pinned by commit SHA. cigen writes the checkout
and cache steps itself and pins them, so they change when cigen is upgraded.

## What runs less

Against Vendure's own gate, modelled from `detect-changes.sh` and the push filter on the same 303 commits:

| Jobs                         | Both ran | Only Vendure's gate | Only cigen | Neither |
| ---------------------------- | -------: | ------------------: | ---------: | ------: |
| build, codegen               |      154 |                   1 |          0 |     148 |
| unit tests (3 Node versions) |      462 |                   3 |          0 |     444 |
| other packages' e2e          |      462 |                   3 |         9¹ |     444 |
| core's e2e                   |      246 |                 219 |         9¹ |     444 |
| dashboard e2e (4 shards)     |      192 |                   4 |        284 |     732 |
| dashboard lint and i18n      |       48 |                   1 |         10 |     244 |

¹ The first commit after each of the three moves of the `postgres:16` tag, below.

cigen ran 4,212 jobs to the gate's 4,789, 12% fewer. Most of the difference is core's e2e suite on the 73 commits that
changed only other packages. Where only Vendure's gate ran a job (one to four commits in each row), the change was to a
README or changelog inside a package, which Vendure's filter counts and cigen's inputs exclude.

Job-minutes depend on how the time of a combined e2e job divides between core and the other packages, which Vendure's
runs don't report separately. From four e2e job logs, a core-only job takes about 0.84 of the combined job, and a
packages-only job about 0.25 of it: setup, the build and the slowest plugin suite. Our estimate uses 0.30, with 0.25 and
0.45 either side:

| Packages-only job, share of the combined job | Vendure's gate |      cigen |   Change |
| -------------------------------------------- | -------------: | ---------: | -------: |
| 0.25, from the logs                          |         33,235 |     26,036 |     −22% |
| **0.30, the estimate**                       |     **33,235** | **27,616** | **−17%** |
| 0.45, pessimistic                            |         33,235 |     31,899 |      −4% |

The cigen figures include the extra dashboard runs and cigen's own planning and gate jobs, about 1.3 job-minutes a push.
With no gate at all, every job on every commit, the same window is 68,457 job-minutes.

## On GitHub Actions

We generated the workflow with cigen 0.4.0 on a public fork,
[cigen-dev/vendure](https://github.com/cigen-dev/vendure/tree/cigen), and pushed three commits:

| Run                                 | What changed         | Jobs run of 37 | Job-minutes |
| ----------------------------------- | -------------------- | -------------: | ----------: |
| [The first commit][run-48442468264] | everything           |             37 |         237 |
| [One plugin test][run-48447394557]  | one file in a plugin |             19 |          77 |
| [An empty commit][run-48448577701]  | nothing              |              2 |          <1 |

[run-48442468264]: https://github.com/cigen-dev/vendure/actions/runs/48442468264
[run-48447394557]: https://github.com/cigen-dev/vendure/actions/runs/48447394557
[run-48448577701]: https://github.com/cigen-dev/vendure/actions/runs/48448577701

- **The one-test commit** changed one e2e test in `packages/v4-upgrade-plugin`. It ran the build, codegen, unit tests
  and the other packages' e2e on every database and Node version, which read that package, and all of them passed. It
  skipped core's e2e suite (12 jobs) and the dashboard's six jobs, none of which reads it. Vendure's gate would also
  have skipped the dashboard jobs, but not core's e2e.
- **The empty commit** ran only cigen's planner and gate. Vendure's push filter starts no run for an empty commit
  either, so this shows how the skip works, not a saving over Vendure's gate. The replay's figures above measure that
  saving.
- **Every job passed,** with one test changed on the fork. On the first run, the other packages' MySQL e2e failed in
  Vendure's own `v4-upgrade-plugin` test "has the state table", which compares a table's columns in an order MySQL
  doesn't guarantee. It fails the same way on Vendure's `master`, on
  [7 December](https://github.com/vendurehq/vendure/actions/runs/47794696374) and
  [5 December](https://github.com/vendurehq/vendure/actions/runs/47505343789). The fork's
  [5e03573](https://github.com/cigen-dev/vendure/commit/5e03573) compares the columns by name; that's the one-test
  commit above.
- **The required check changes name.** Vendure's `all-passed` becomes `cigen_gate`, so branch protection would need the
  new name ([#577](https://github.com/DocSpring/cigen/issues/577) asks for a way to report under an existing one).

## Limits

- **The figures come from a replay.** `cigen replay` decides each job's run or skip from git history, assuming every run
  passed, on the first-parent history of `master`. Vendure's gate is modelled from its script as it stands at the end of
  the window; its one change in the window doesn't change which files count. The fork run checks that the generated
  workflow passes and skips on GitHub Actions, on three commits, not over a history.
- **The minutes are an estimate.** They use median job times from Vendure's runs and the core/packages split above; the
  range is 4% to 22%.
- **Image tags move.** The e2e jobs run their databases by tag, and in CI a job's key covers the digest its tag points
  to. `postgres:16` moved three times in the window, from docker-library's records, and each move reruns the Postgres
  jobs once; we added those runs. The Redis, MariaDB and MySQL tags didn't move.
- **The config differs from Vendure's workflow** in a few places, all in `cigen.yml`:
  - The e2e split, above.
  - Pull requests: Vendure's e2e jobs test only Node 22 on a pull request, and the cigen config tests all three. The
    replay covers pushes to `master` only.
  - The setup action is written out as its three steps, the services use fixed ports, and the Playwright browser cache
    is left out.
  - SonarQube is left out, since it needs Vendure's token.
  - MySQL's `command: --skip-log-bin --performance-schema=OFF` was left out of the replay and the fork run: we wrote the
    config before 0.4.0, when the GitHub provider refused `command` on a service. 0.4.0 accepts it
    ([#531](https://github.com/DocSpring/cigen/issues/531)). It changes MySQL's speed, not which jobs run.
- **Vendure's `actions.lock` needed the generated SHA pins listed by hand.** Vendure checks every action ref against a
  lockfile, and cigen doesn't yet write its pins there ([#600](https://github.com/DocSpring/cigen/issues/600)).

## Try it on your repository

[`cigen replay`](/docs/replay/) runs the same estimate on your own history, with no CI, and
[`cigen explain`](/docs/cli/) shows what each job's key covers. The [converting guide](/docs/converting/) takes an
existing workflow to a cigen config.

## Method

- **Vendure's config:** read at [be5496848](https://github.com/vendurehq/vendure/tree/be5496848) (7 December 2026),
  where the lines and refs were counted.
- **The replay:** 303 first-parent commits on `master`, from the one after
  [a97774ae8c](https://github.com/vendurehq/vendure/commit/a97774ae8c) to be5496848 (9 October to 7 December 2026):
  10,605 job runs, with the cigen 0.4.0 release.
- **Vendure's gate:** the push `paths:` filter and both flags of `detect-changes.sh`, applied to each commit's changed
  files.
- **Minutes:** each job's median time from 137 successful push runs; SonarQube and `all-passed` left out on both sides.
  Vendure's `detect-changes` job counts on each push its filter lets through, and cigen's planner and gate on every
  push.
- **Image tag moves:** `postgres:16`'s moves on 12, 18 and 26 November, from docker-library/official-images and Docker
  Hub.
- **The fork run:** cigen 0.4.0 on cigen-dev/vendure, 10 December 2026. Besides the generated workflow and its
  `actions.lock` entries, the fork removes Vendure's other workflows and changes the one MySQL test above. Job-minutes
  from each job's start and end times, not billing.
- **Correctness:** every skip was checked against the commit's changed files and what the job reads.
