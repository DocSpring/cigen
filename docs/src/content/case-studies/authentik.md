---
title: authentik
description:
  authentik's push CI is seven files and 924 lines. One 526-line cigen config replaces them with no change to the
  repository, and every schema change still ran the jobs that read it.
project: goauthentik/authentik
repository: https://github.com/goauthentik/authentik
commit: e57aa95c127ec08b1e0b37875dee181d322e7762
studied: 2026-12-09
draft: false
---

authentik is an open-source identity provider. One repository holds a Django server, a Go proxy and LDAP/RADIUS
outposts, a Rust server, a TypeScript web UI and the documentation site, and an OpenAPI schema joins them: clients for
TypeScript, Go and Rust are generated from `schema.yml` and committed next to the code that uses them. Its push CI runs
every job on every push.

We wrote a cigen config for five of its workflows, without changing authentik, and replayed 1,500 commits of its history
with cigen 0.3.0. What we found:

- **One file in place of seven.** The five workflows, the setup action and its compose file come to 924 lines (874 of
  code). The cigen config is one file of 526 lines (463 of code): 43% fewer lines and 47% less code.
- **Fewer action refs to maintain.** authentik already pins all 56 of its hand-written action refs by commit SHA. In the
  cigen config, 10 are left to maintain; cigen writes the checkout and the rest, each pinned.
- **The generated clients stay covered.** Every commit that changed `schema.yml` (47 commits) or a generated client (55,
  12 and 13 for TypeScript, Go and Rust) ran every web, outpost and generator job that reads it.
- **No change to authentik's repository, and it runs on GitHub Actions.** Every difference from authentik's CI is in the
  cigen config. On a public fork, with cigen 0.4.0, every generated workflow passed, and a commit that changed nothing
  skipped 46 of CI - Main's 120 jobs.
- **About 29% fewer job-minutes.** Over 1,500 commits, cigen skipped 42.7% of job runs and job-minutes came out 29.3%
  lower, with no false skip.

## How authentik's CI runs today

The push CI is five workflows at
[e57aa95c12](https://github.com/goauthentik/authentik/tree/e57aa95c12/.github/workflows): `ci-main` (lint, the Python
tests, the Rust jobs, the client generator), `ci-web`, `ci-outpost`, `ci-docs` and `ci-api-docs`. A local
[setup action](https://github.com/goauthentik/authentik/blob/e57aa95c12/.github/actions/setup/action.yml) installs
system packages, Python, uv, Node and Go, and starts Postgres and an S3 stand-in from its own `compose.yml`.

None of the five has a path filter, so every push runs every job: 81 job runs a push in the part we converted. The
Python unit and migration tests run as 20 shards each, ten for each of two Postgres versions. The shards share one
random seed, drawn by a job of its own:

```yaml title=".github/workflows/ci-main.yml"
test-make-seed:
  runs-on: ubuntu-26.04
  steps:
    - id: seed
      run: |
        echo "seed=$(printf "%d\n" "0x$(openssl rand -hex 4)")" >> "$GITHUB_OUTPUT"
  outputs:
    seed: ${{ steps.seed.outputs.seed }}
```

Each shard shuffles the suite with that seed and takes its slice, so the slices cover the suite only when the seed is
the same in every shard.

## One file in place of seven

Counted at e57aa95c12, in-scope jobs only:

| File                       | Lines | Code |
| -------------------------- | ----: | ---: |
| `ci-main.yml`              |   354 |  334 |
| `ci-web.yml`               |   106 |  101 |
| `ci-docs.yml`              |    97 |   94 |
| `ci-api-docs.yml`          |    86 |   82 |
| `ci-outpost.yml`           |    85 |   80 |
| setup `action.yml`         |   156 |  144 |
| setup `compose.yml`        |    40 |   39 |
| **authentik, seven files** |   924 |  874 |
| **cigen.yml**              |   526 |  463 |

Code lines leave out comments and blank lines. authentik's four `-mark` jobs, which sum up each workflow for branch
protection, aren't counted: cigen generates its own [`cigen_gate`](/docs/skipping/) for that. The `prev-stable` action
(26 lines) is used on both sides, so it's on neither.

Most of the saving is setup. The setup action and its compose file become a few named commands and the
[services module](/docs/modules/), which starts Postgres for the 11 kinds of job that need it, and the blocks each
workflow repeats are written once.

## Fewer action refs to maintain

authentik pins every action by commit SHA, which is the safe way to use third-party actions, and maintains 56 of those
pins by hand: 46 in the workflows and 10 in the setup action. In the cigen config, 10 remain, in the steps it still
writes itself: the apt, Python, uv, Go, Rust toolchain, golangci-lint, kind and tool-install actions. cigen writes the
checkout and every other step it generates, and
[pins each one to a full commit SHA with its release tag in a comment](/docs/skipping/#the-actions-cigen-writes).

Two tools floated inside pinned actions in the trial: golangci-lint, whose action is given no `version:`, and the
nightly rustfmt toolchain, which the job installed with a raw step. Neither changes a job's hash, in cigen 0.3.0 or in
authentik's CI. Since 0.4.0, the `rust` module installs a nightly beside `rust-toolchain.toml` and hashes it by date
([#447](https://github.com/DocSpring/cigen/issues/447)); golangci-lint still floats unless its action is given a
version.

## The schema and its clients

In a cigen config each job lists what it reads, and cigen hashes those files into the job's key. A job skips when a run
with the same key already passed; `cigen_gate` then reports that pass, so the required check stays green without running
the job again. Change any input and the job runs.

For authentik, the hard part of those lists is the schema. The web UI is typed against the TypeScript client, the
outposts build against the Go client, and the generator job reads `schema.yml` with every language. The trial config
names inputs in groups, and two of them name the schema directly:

```yaml
# fragment
input_groups:
  # The outposts: Go under cmd/ and internal/, the committed Go API client, and what they embed.
  go:
    - 'cmd/**'
    - 'internal/**'
    - 'packages/client-go/**'
    - '/web/static.go'
    - '/web/static_outpost.go'
    - 'web/authentik/**'
    - '/go.mod'
    - '/go.sum'
    # ... four more files the outposts embed or read
    # The API the client was generated from: a schema change reruns the outposts even before the client is regenerated.
    - '/schema.yml'
  # The web UI: everything under web/ but the Go files, and the API it's typed against.
  web:
    include: ['web/**', '/schema.yml']
    exclude: ['web/*.go', '**/*.md']
```

The outposts reading `schema.yml` is an over-read on purpose. The Go client is generated from a filtered schema, and 37
of the 47 commits that changed the schema left it unchanged, so those outpost runs weren't needed. It's the safe side of
the trade: a schema change can't skip the outposts before someone regenerates the client.

In the replay, every commit that changed `schema.yml` (47), `client-ts` (55), `client-go` (12) or `client-rust` (13) ran
every web, outpost and generator job that reads it.

[`cigen explain`](/docs/cli/) shows what a job's key covers. For the Go lint job, trimmed:

```text
Job `outpost_lint` in workflow `ci`

Declared inputs:
  @go
    /schema.yml (1 file)
      schema.yml
    cmd/** (3 files)
    internal/** (97 files)
    packages/client-go/** (138 files)
    ...
Derived inputs:
  command:go_setup
  .github/golangci.yml (named in a step)
  go.mod (named in a step)
  go.sum (lockfile)

Toolchains (root lockfiles and pins added to the hash; a file `inputs` or a step names is hashed anyway):
  go: added, the job's `toolchains`
  node: not added, narrowed away: no module, `toolchains` entry or command of the job names it
  python: not added, narrowed away: no module, `toolchains` entry or command of the job names it
  rust: not added, narrowed away: no module, `toolchains` entry or command of the job names it
  ...
```

The lint job's key covers the Go sources, the Go client, the schema, the lint config a step names and `go.sum`. A change
to `uv.lock` or `pnpm-lock.yaml` doesn't rerun it.

## The shared seed

A job with no inputs, like `test-make-seed`, has nothing to hash, so it runs on every push, and in cigen a job runs
whenever a job it needs runs. Left as it is, the seed job would make all 40 test shards run on every push. The trial
config gives each shard the seed from the workflow run's ID instead, one number per run and the same in every shard:

```yaml
# fragment
test_unittest:
  inputs: ['@python', '@test_support']
  matrix:
    {
      psql: [14-alpine, 18-alpine],
      run_id: ['1', '2', '3', '4', '5', '6', '7', '8', '9', '10'],
    }
  env:
    {
      CI_RUN_ID: '${{ matrix.run_id }}',
      CI_TOTAL_RUNS: '10',
      CI_TEST_SEED: '${{ github.run_id }}',
    }
  steps:
    - python_setup
    - run: uv run make ci-test
```

cigen hashes the expression as written, not its value, so the shards still skip together when their inputs haven't
changed, and run together, with one shared seed, when they have.

## What runs less

Over 1,500 commits, 121,500 job runs, cigen skipped 51,857 (42.7%). Against the median time of each job on authentik's
own CI, that's 885,438 job-minutes down to 625,823, 29.3% fewer. cigen's plan and gate jobs add an estimated 1 to 1.5
job-minutes a push, about 0.2% of the 590 a push takes now (`cigen plan` took 57 seconds on authentik; we haven't timed
the jobs on Actions), which leaves about 29%. The share held steady across the window: in the fixed-tag replay below,
43.6% in the last 100 commits and 42.8% in the last 300.

These figures count the moves of the Postgres image tags the test jobs use (see [Limits](#limits)). The shares by job
below come from the replay that holds the tags fixed, which skips 43.0% overall; the jobs on Postgres skip up to about
two points less than shown.

| Jobs                                         | Runs skipped | Why they skip                            |
| -------------------------------------------- | -----------: | ---------------------------------------- |
| Rust lint and rustfmt                        |         ~92% | most commits don't touch the Rust server |
| oxlint fixtures, locale catalogs             |         ~89% |                                          |
| Web lint, build and test                     |        76.1% | Python, Rust and translation commits     |
| Docs and API docs                            |        73.0% |                                          |
| Python lint                                  |        61.6% | web, docs, Rust and `.github` commits    |
| Python unit, integration and migration tests |         ~55% |                                          |
| Outposts (lint, test and six builds)         |        53.3% |                                          |
| Rust tests                                   |        48.9% |                                          |
| Client generator                             |        40.6% | reads every language                     |
| OpenID conformance                           |        35.3% |                                          |
| Migration lint                               |        16.9% |                                          |
| Spellcheck                                   |         0.3% | reads the whole tree                     |
| Migrations from the last stable release      |           0% | checks out a tag that isn't in the tree  |

The migration test from the last stable release is the one heavy job that never skips: it checks out the latest release
tag, which no file in the tree names, so nothing in its key changes when a new release lands. It's 20 shards on every
push, so it's a large share of what's left.

The Go outposts need the Python server's migrations for their tests, so a Python change reruns the outpost tests, and
the outpost builds that need them. That chain costs about 0.4% of the minutes.

## On GitHub Actions

After the replay, we generated authentik's CI with cigen 0.4.0 on a public fork,
[cigen-dev/authentik](https://github.com/cigen-dev/authentik/actions). That run covers more than the replay: CI - Main,
Outpost, Web and Docs in full, with the container builds, the e2e tests and publishing passed through unchanged. One
config of 935 code lines generates all four, in place of 1,196 in five files, and the action refs written by hand go
from 107 to 49.

- **Every workflow passed,** on push and on pull requests. The push run of CI - Main needed its failed jobs rerun twice,
  both times for runner flakes in jobs passed through unchanged: an apt index without Ubuntu's lists, and the Selenium
  e2e tests.
- **A commit that changed nothing ran only what has no inputs.** On a pull request with an empty commit, CI - Main
  skipped 46 of its 120 jobs, Outpost 8 of 10, Docs 3 of 9 and Web 3 of 5, and every workflow's `cigen_gate` passed.
  What still ran has no inputs by design: the container builds, the e2e tests and publishing.
- **CI - Main took 29% fewer job-minutes on that commit:** 538 against 758 for the
  [full run](https://github.com/cigen-dev/authentik/actions/runs/48390633986), measured from each job's start and end
  times ([run](https://github.com/cigen-dev/authentik/actions/runs/48410044734)).
- **The required checks change name.** authentik requires four checks, `ci-core-mark` and three more. Under cigen each
  becomes the workflow's gate, `cigen_gate_<workflow>`, so branch protection would need the new names
  ([#577](https://github.com/DocSpring/cigen/issues/577) asks for a way to report under an existing name).

## How we checked it

The first full replay had two false skips, and both were mistakes in our inputs:

- [4f6fc1cfe9](https://github.com/goauthentik/authentik/commit/4f6fc1cfe9) changed `tests/decorators.py`, which the
  server's unit tests import, and our inputs for them didn't include it.
- [595b2310cd](https://github.com/goauthentik/authentik/commit/595b2310cd) moved the image pin in `tests/compose.yml`,
  which the OpenID tests read back, and our inputs for them didn't include it either.

The replay check found both: for each skip, it compared the commit's changed files with what the skipped job reads. We
added a `test_support` group (`tests/*.py`, `/tests/compose.yml` and the GeoIP fixtures) to the three test jobs that
load it, and replayed again. Exactly those commits changed, plus one more that now runs the unit tests without needing
to, and no false skip remains.

Two inputs, on the locale lint job, named files that don't exist. cigen 0.3.0 accepted them without a word, so we found
them by reading. Since 0.4.0, `cigen validate`
[warns about an input that matches nothing](/docs/inputs/#inputs-that-match-nothing), and `--strict` fails on it.

## Limits

- **The figures come from a replay.** `cigen replay` decides each job's run or skip from git history, assuming every run
  passed, on the first-parent history of `main`. The fork run checks that the generated workflows pass and skip on
  GitHub Actions, on two commits, not over a history. authentik's 20-shard test jobs would lose a pass to any flaky
  shard, which a replay can't see. GitHub's 10 GB cache limit isn't modelled either.
- **Image tags move.** The test jobs run Postgres by tag (`14-alpine`, `16`, `18-alpine`), and in CI a job's key covers
  the digest its tag points to, so each move of a tag reruns the jobs on it once. No registry records a tag's past
  digests, so the replay held the tags fixed, and we added the moves afterwards from
  [docker-library/repo-info](https://github.com/docker-library/repo-info), which records each one: 14, 22 and 16 moves
  in the window, touching 34 of the 1,500 commits. That takes the skips from 43.0% to 42.7%. Replay's most cautious
  mode, which runs every job on a tagged image on every commit, gives 17.8%; real CI doesn't do that, because it hashes
  the digest. The S3 stand-in's `latest` tag didn't move in the window.
- **The replay left out the jobs that need authentik's secrets:** the container image builds and the tests that use
  those images (`test-e2e`, `test-e2e-web`, `test-container`), publishing, the pull-request comment, the docs container,
  the API docs deploy and the Codecov uploads.
- **The config differs from authentik's CI in five places,** all in `cigen.yml`. Three were workarounds for cigen 0.3.0,
  and 0.4.0 fixes them; the replay used the 0.3.0 config.
  - A test database password without URL-unsafe characters, because the 0.3.0 services module refused one. 0.4.0
    percent-encodes it ([#446](https://github.com/DocSpring/cigen/issues/446)).
  - A plain `pnpm install` for the web UI, which links the TypeScript client through a symlink the 0.3.0 node module
    couldn't follow. 0.4.0 reads the package where the link leads
    ([#445](https://github.com/DocSpring/cigen/issues/445)).
  - Raw setup steps for the nightly Rust job and for Go. 0.4.0 has a nightly toolchain in the `rust` module
    ([#447](https://github.com/DocSpring/cigen/issues/447)) and a `go` module
    ([#448](https://github.com/DocSpring/cigen/issues/448)).
  - Stand-in files for the web build the outposts embed, as authentik's own jobs create.
  - The test seed from the run ID, above.

## Try it on your repository

[`cigen replay`](/docs/replay/) runs the same estimate on your own history, with no CI, and
[`cigen explain`](/docs/cli/) shows what each job's key covers. The [converting guide](/docs/converting/) takes an
existing workflow to a cigen config.

## Method

- **authentik's config:** read at [e57aa95c12](https://github.com/goauthentik/authentik/tree/e57aa95c12) (8 December
  2026), where the lines were counted. Five push workflows, `ci-main`, `ci-web`, `ci-outpost`, `ci-docs` and
  `ci-api-docs`: 27 jobs and 81 job runs a push in the part we converted.
- **The replay:** 1,500 first-parent commits on `main`, from
  [85bab74e76](https://github.com/goauthentik/authentik/commit/85bab74e76) to e57aa95c12 (9 September to 8 December
  2026), with the cigen 0.3.0 release.
- **Minutes:** each job's median time from 104 green runs on `main`, about 20 of each workflow, which comes to 590
  job-minutes a push when every job runs.
- **Image tag moves:** each digest change of the Postgres tags, from docker-library/repo-info, reruns the jobs on that
  tag, and the jobs that need them, at the first commit after it.
- **Correctness:** every skip was checked against the commit's changed files and what the job reads, and every commit
  that changed the schema or a generated client was checked for the jobs that read it.
- **The fork run:** cigen 0.4.0 on cigen-dev/authentik, 10 December 2026; job-minutes from each job's start and end
  times, not billing.
