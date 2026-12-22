---
title: Estimate skipping
description: cigen replay estimates how many job runs cigen would have skipped over a project's git history, with no CI.
---

`cigen replay` walks a project's git history and works out, commit by commit, which jobs cigen would have run and which
it would have skipped. It needs no CI and changes nothing: each commit is checked out in a temporary worktree, and the worktrees are
removed afterwards.

The result is an **estimate from a model**, not a measurement of real CI. It says so in its output, and the
[model](#the-model) below says exactly what it assumes.

```sh
cigen replay --last 100                 # the last 100 commits of HEAD
cigen replay v1.2.0..main               # a range (first-parent history)
cigen replay --last 100 --format json   # the same, as data
```

## What it does for each commit

1. Checks the commit out in the temporary worktree.
2. Loads the config: the commit's own, or the one given with `--config`.
3. Picks the workflows that run on every push to the replayed branch, reading each workflow's `on` (see
   [triggers](#triggers)).
4. Leaves out jobs whose `if:` doesn't hold on a push, or may not, and the jobs that need them, and counts a job that
   can't skip in generated CI as **ran**: one with no `inputs`, the `cigen_install` job, and a run that can't run the
   `cigen_install` job's build.
5. Hashes every other job exactly as [`cigen hash --job`](/docs/cli/#cigen-hash) does in CI, with the job's declared
   inputs and everything cigen [derives](/docs/inputs/#derived-inputs): lockfiles, toolchain pins, files the steps name,
   the files its modules contribute, the job's definition, and the hashes of the jobs it `needs`. So a job reruns when a
   job it needs would have run, as in CI. A [floating Rust channel or loose Node
   version](/docs/skipping/#floating-toolchains) is resolved as of the commit's date rather than today (see [the
   model](#the-model)).
6. Counts the job as **skipped** if a run of the same job with the same hash already passed and recorded its pass on an
   earlier commit of the replay, and its marker hasn't expired; otherwise as **ran**. A run records as the generated
   workflow does: a job whose download may pass on nothing (`continue-on-error`, an `if:`, a
   `pattern` and the rest) records only when each job it downloads from that checks its own pass in the job ran its
   steps, and never behind one it can't read (see [artifacts between jobs](/docs/skipping/#artifacts-between-jobs)).
7. In a [`skip: planner`](/docs/skipping/#the-planner) workflow, counts a job that would have skipped as **ran** when
   a job that needs it runs, directly or through other jobs, or one the planner leaves out needs it: the planner runs
   every job a running job needs, since a skipped job leaves no outputs or artifacts behind. A job in a running job's
   [`after`](/docs/jobs/#after) can still skip. So can a producer whose
   [`artifacts:`](/docs/skipping/#handing-outputs-on-with-artifacts) every running job that needs it restores, taking
   nothing else from it: those are the same edges the generated planner gets. The jobs table
   notes each: "ran after passing when `build` ran", "skipped while `build` ran: it's in their `after`" and "skipped
   while `build` ran: they restore its `artifacts:` from its pass" (`ran_for`, `skipped_while` and `restored_while` in
   JSON). Under `skip: in_job` each job checks its own
   pass, so a job skips even when a job that needs it runs.

Steps 1 to 5 run in parallel, one worktree per worker (unreleased, on main): a commit's hashes depend only on that
commit. Steps 6 and 7 then run in commit order, since a pass one commit records is what a later one finds.

For this config, over five commits:

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        inputs: ['src/**', 'tests/**']
        steps:
          - run: cargo test --locked
      docs:
        image: ubuntu-latest
        inputs: ['docs/**']
        steps:
          - run: npm run docs
      audit:
        image: ubuntu-latest
        steps:
          - run: cargo audit
```

```text
$ cigen replay --last 5 --commits --durations durations.json
cigen replay: an estimate from git history, not a measurement.
Model: every run passed; a job skips when its hash already ran on an earlier commit of this replay; first-parent history of one branch; a pass expires after 7 days unused (by commit date).
Note: every commit counts as a push of its own; CI runs only on the last commit of each push, so a branch pushed several commits at a time skips less than this says.
Note: every run is assumed to pass; a failed run records no pass, so real CI skips less.
Note: GitHub's cache has a size limit per repository (10 GB by default) and evicts the oldest entries past it, so pass markers can go before 7 days and real CI skips less.
Note: pull requests aren't modelled; in CI they can also reuse the branch's passes, so real CI skips more there.
Note: a GitHub `strategy.matrix` job counts one run per entry. In CI each entry has its own hash and skips on its own, but every entry hashes the same inputs, so with every run passing they skip or run together.
Config: each commit's own
Workflows: every one that runs on each push to the branch (use --workflow to choose)
Branch: main
Commits: 5

fea7ca1639 2026-01-01 Add the parser: ran audit, docs, test; skipped nothing
0c3a1e0df1 2026-01-02 Fix a typo in the README: ran audit; skipped docs, test
1a86801b7f 2026-01-03 Handle empty input: ran audit, test; skipped docs
cd706ae58b 2026-01-04 Update serde: ran audit, docs, test; skipped nothing
969a3f3374 2026-01-05 Document the parser: ran audit, docs; skipped test

job       ran  skipped  skip rate
audit       5        0         0%  (always runs: it has no `inputs`)
docs        3        2        40%
test        3        2        40%

Skipped 4 of 15 job runs (26.7%).
Estimated CI minutes saved: 30 of 85.
```

"Update serde" changed only `Cargo.lock`, which no job lists in its `inputs`, and both jobs still ran: the lockfile is a
derived input. `audit` has no `inputs`, so CI never skips it, and neither does the replay.

## Triggers

Replay models pushes to one branch: the branch HEAD is on with `--last`, or the branch a `<from>..<to>` range ends at. A
workflow counts only if it runs on every push to that branch. Its `on` comes from the workflow's `github:` block, then
the top-level `github:` block, then cigen's default (pushes to `main`, pull requests and merge queues). A workflow is
left out when its `push` trigger:

- is missing (the workflow runs only on pull requests, a schedule or by hand);
- has `paths` or `paths-ignore`;
- has only `tags`;
- names branches that don't include the replayed branch, or ignores it.

Counting such a workflow would credit cigen with runs GitHub's own filter saved. The output lists each workflow it left
out and why (`left_out` in JSON). Name a workflow with `--workflow` to count it anyway.

A job whose `github:` block has an `if:` counts only when its condition holds on every push to the replayed branch.
Replay reads it as GitHub would on a push: `github.event_name` is `push`, `github.ref` and `github.ref_name` name the
branch, `github.base_ref` and `github.head_ref` are empty, `github.event.pull_request` is null, the push didn't create
or delete the branch, and the jobs before it passed. So `github.event_name != 'pull_request'` and
`!github.event.pull_request.head.repo.fork` count. A condition that's false on a push (pull requests only, tags only) is
left out, with every job that needs it (a job in a stage that needs its stage included), and so is one that depends on
what replay can't tell: who pushed (`github.actor`), a job's outputs, `vars`, the commit message. A cigen `matrix:`
job's `if:` is read per instance, with the instance's values filled in, so an instance whose `if:` is false
(`matrix.os == 'linux'` for the `mac` instance) is left out on its own, and a job that needs it is left out too. They're
listed the same way, each with why (`left_out_jobs` in JSON). Replay takes every push as an update to a branch that
exists, so `github.event.created` and `github.event.deleted` are false. An `if:` with text around a `${{ }}`
(`${{ github.event_name }} == 'push'`) is a string to GitHub, and holds whenever it isn't empty.

Replay takes a job it leaves out as never running on a push, whether its `if:` is false or replay can't tell: CI
records a pass only when a job runs and passes, so it never has one. Under `skip: planner` the planner plans a job
whatever its `if:` says about the push (it reads only `failure()`, `always()` and `cancelled()`), so it plans that job
on every push, and the jobs it needs run every time too. That **understates** the skips of those needs when an `if:`
replay can't tell holds on most pushes (`github.actor != 'dependabot[bot]'`). If replay can't read a `skip: planner`
workflow as the planner would (a config `cigen generate` refuses), every run at that commit counts as ran, and the
report says so in a note.

## The model

Everything the estimate assumes, and which way each assumption moves the number:

- **Every commit is a push of its own.** CI runs only on the last commit of each push, so a branch where several commits
  arrive at once has fewer runs and fewer skips. Replay **overstates** the skips there. A branch that receives one
  squash-merged pull request at a time is close to one commit per push.
- **Every run passed.** Replay reads no CI history, so it can't know which runs failed. A failed run records no pass,
  so the next commit runs the job again. Replay **overstates** the skips of a project with failures.
- **Passes expire.** On GitHub a pass expires after 7 days unused, measured by commit date, as GitHub's cache evicts
  entries nobody has read for 7 days. A hit refreshes the marker. GitHub also limits a repository's cache (10 GB by
  default) and evicts the oldest entries past it, which can take a marker sooner. Replay doesn't model the limit, so it
  **overstates** the skips of a repository that fills its cache. On CircleCI a pass expires 15 days after it's saved,
  and a hit doesn't renew it: CircleCI's cache saves a key once and keeps it for 15 days unless the organization's usage
  controls set less. `--expiry-days` sets another number of days, and `--no-expiry` turns expiry off.
- **One branch, first-parent history.** Commits that came in on a merged branch aren't replayed. Pull requests aren't
  modelled, and in CI they can also reuse the branch's passes, so replay **understates** the skips on pull requests.
- **One provider at a time.** A config with a GitHub provider is replayed as GitHub runs it, and only its GitHub
  workflows count. A CircleCI-only config is replayed as its setup job continues the pipeline (see
  [CircleCI](#circleci)).
- **A GitHub `strategy.matrix` job counts one run per entry**, worked out as GitHub does from its dimensions, `include`
  and `exclude`. In CI each entry has its own hash and skips on its own, but every entry hashes the same inputs, so with
  every run passing they skip or run together. A matrix built from an expression (`${{ fromJSON(...) }}`) can't be
  counted, so it counts as one run per commit, and the output names it.
- **A cigen `matrix:` job is one job per instance** (`test-1_80`, `test-1_81`), as generated, each hashed with its
  entry as its hash step does.
- **A job or matrix entry on Windows skips like any other, from 0.2.1.** The install step installs the release that
  generated the workflow, and 0.2.1 is the first with Windows builds. When the release replay models is older, every
  Windows run always runs, and the output says so. Replay models its own version; set `CIGEN_REPLAY_VERSION` (`0.2.1`)
  to model another. With [`cigen_install: { job }`](/docs/skipping/#installing-cigen-on-the-runner), a run on another OS
  or architecture than the install job (or on a runner cigen can't resolve) always runs, as it can't run that job's
  build, and when cigen can't tell the install job's own platform, every run but a Linux one does. A runner's platform
  comes from its labels (`windows-latest`, `macos-15`, `ubuntu-24.04-arm`, or `windows` among a self-hosted runner's
  labels; Depot's labels read as the GitHub label they mirror, so `depot-windows-2025` is
  Windows), with each matrix entry's values filled in, a nested key included (`${{ matrix.platform.runs-on }}`). Entries
  are built as GitHub builds them: an `exclude` or `include` matches leaf by leaf, ignoring case, and a matching
  `include` adds only its keys that aren't the matrix's own. A run whose runner is any other expression
  (`${{ inputs.runner }}`, `${{ matrix.os || 'ubuntu-latest' }}`, a runner group named by an expression with no labels)
  can't be told, so it always runs, under either install.
- **A change to `.gitattributes` doesn't rerun Windows jobs.** On a Windows runner it can change the bytes checked out
  (line endings), and so the hash, but replay hashes each commit's files as one Linux checkout and only counts
  `.gitattributes` where a job's inputs name it. Replay **overstates** the skips of Windows jobs at such commits.
- **A job cigen can't hash at a commit counts as ran there**, as CI's hash step would fail and record no pass. The
  output lists each one with its commit (`hash_errors` in JSON).
- **A floating Rust channel resolves as of each commit's date** (UTC): `stable` at a commit of 3 March is the latest
  stable released by then, read from the dist server's list of every release
  (`static.rust-lang.org/manifests.txt`, fetched once per replay). So a job that uses one reruns after each release, as
  it would in CI. Replay can't fetch the list offline: it stops and says so, and `--no-resolve` treats every channel as
  never changing, which **overstates** the skips. The channels met are listed (`floating_channels` in JSON).
- **A loose Node version resolves the same way**: `22` at a commit of 3 March is the newest Node 22 released by then,
  from the release dates in `nodejs.org/dist/index.json` (fetched once per replay, only if a job needs it). It's
  listed as `node 22`.
- **A job in an image by tag counts as running on every commit.** In CI a job's hash covers the digest its image's
  tag (`rust:latest`, `postgres:17`) points to when it hashes (see
  [moving image tags](/docs/skipping/#moving-image-tags)), but no registry keeps a tag's past digests, so replay can't
  know when one moved. By default every job with an image tag (its own, a container's or a service's) runs on every
  commit, which **understates** the skips; the jobs and their tags are named in a note. `--assume-fixed-images` treats
  every tag as never changing instead, which **overstates** them (as does `--no-resolve`). Run both for the range the
  real number lies in. With either, the note says when Docker Hub last pushed each tag, if that's on or after the
  first commit replayed, since such a tag moved at least once. An image pinned by digest is exact and skips as usual.
- **A job that uses an action by tag or branch counts the same way**. In CI its hash covers the
  commit the tag or branch (`actions/setup-node@v4`) points to (see
  [actions by tag](/docs/skipping/#actions-by-tag-or-branch)), and no server keeps where a ref pointed in the past, so
  by default the job runs on every commit, and `--assume-fixed-images` treats the ref as never changing. An action
  pinned to a full commit SHA skips as usual.
- **A job with a [command input](/docs/inputs/#command-inputs) counts as running on every commit**. Replay never runs a command, and can't know what one printed at a past commit. `--assume-fixed-commands`
  treats the output as never changing instead, for the upper bound, as does `--no-resolve`.
- **The first commit runs everything**: there are no passes yet, as when a project starts using cigen.
- **The hash comes from the cigen you run.** Its version is part of every hash, so it's the same for the whole replay.

### Image tags: which number to expect

With jobs in images by tag, the two numbers can be far apart. In one trial over 40 commits, ten of seventeen jobs used
service images by tag (`postgres:17-alpine`, `redis:7-alpine`, `elasticsearch:8.19.23`), and replay skipped 14% of the
job runs by default and 26% with `--assume-fixed-images`. Live, the planner hashes the digest each tag points to when
it runs, so a job skips whenever its tag hasn't moved since the pass it finds. The real number is the upper bound less
the runs after each tag moved: close to it for tags that are seldom pushed again, lower for tags that follow every
upstream patch.

- An exact version tag (`elasticsearch:8.19.23`) still counts as a tag: a publisher can push it again (a rebuilt
  base image, a security fix), and only a digest is fixed. Such tags move rarely, so the upper bound is the better
  guide for them. Tags such as `latest`, `2` or `7-alpine` move with each new upstream release.
- The note that names the jobs held back also says when Docker Hub last pushed each tag, if that's on or after the
  first commit replayed: such a tag moved at least once in the range, so the jobs that use it ran at least once more.
- Pinning an image by digest (`postgres:17-alpine@sha256:…`) makes replay exact for it and changes what the planner
  does: a job reruns only when you change the digest in the config, never when the tag moves upstream. You choose when
  to take a new image, and a dependency bot can raise a pull request for it.

A replay says how far it has got on stderr, every 10 commits or every 30 seconds, with an estimate of the time left
at its pace so far. `--records <file>` writes each commit's result to the file as a JSON line as
soon as it's replayed, the same record as in the JSON report's `commits`, so a replay stopped by a timeout keeps what it
finished.

Ctrl-C or SIGTERM stops a replay between commits and removes its worktrees. It still prints its report, over the commits
it finished, with `interrupted` (`after` commits of the `of` asked for) in JSON and the count in the text, and exits
with status 130, never as if the replay were complete. A worktree left by a replay that was killed
outright is removed at the start of the next one. Replay turns off the repository's git hooks and Git LFS downloads
while it checks commits out.

## CircleCI

_Unreleased, on `main`._

When the config given with `--config`, or the project's config as it is now, generates only for CircleCI, replay
follows the pipeline through its setup job: replay runs the same `cigen` commands the
generated setup job runs, with the same arguments, read from the generated config. For each commit it:

1. Generates the config (once for each distinct config) and reads the setup job's hash, flags, plan and rerun lines.
2. Hashes every job with the setup job's own `cigen plan --hash-dir` line, then reads the commit's flags as
   `cigen flags` does. On `main`, every `changed_from_main` job is off, as `cigen baseline` makes it there.
3. Writes the passes recorded so far, minus expired ones, where the setup job restores them, and runs the plan line
   (the rerun line when the flags ask for a rerun).
4. Reads which jobs the continued pipeline runs, evaluating its workflows' `when` conditions and branch filters for a
   push to the branch, and counts every other job the config could run as skipped. A job that ran records its pass.

So a job the plan runs because a job after it needs it counts as ran, whatever its own pass, as in CI. Hashing and
flags run in parallel, one worktree per worker. The decisions then run in commit order.

The report states what replay assumes:

- Each commit is a push of its own to the branch, with every pipeline parameter at its default. Schedules, API
  triggers and parameters set by hand aren't replayed.
- A pass lasts 15 days from its save (see [the model](#the-model)).
- Placements aren't replayed: every job runs in its default form, and `when_placed` jobs don't run.
- Approvals count as approved, so the jobs after one count as runs.
- At a commit where a setup step fails, or uses a pipeline value replay can't know (`pipeline.schedule.name`), the
  setup job would continue the ungated pipeline, so every job counts as ran. The report names how many commits that hit
  and the first reason.

`--workflow` isn't accepted for CircleCI: the setup job decides the whole pipeline.

## Trying cigen on a project that doesn't use it yet

A project that has never used cigen has no config in its history. Write one, keep it outside the repository's history
(or uncommitted), and pass it with `--config`. Replay then applies that config to every commit and hashes each commit's
own files. Its modules are checked against the replayed repository, wherever the config file is, and again at each
commit. At a commit they don't fit (no `Cargo.toml` yet for the `rust` module), CI's hash step would fail and every job
would run, so replay counts every job as ran there and lists the commit with `module_error`.

```sh
cigen replay --last 200 --config ../my-cigen.yml --workflow ci --durations ../durations.json
```

Without `--config`, replay uses each commit's own config. A commit with no config is listed with `no_config` and left
out of the counts. A commit whose config this version of cigen can't load (often one written for an older version,
before the schema became strict) is listed with `config_error` and left out too; the text output shows the first error.
A commit whose config has no GitHub provider is listed with `no_github` and left out.

## Options

| Option                    | What it does                                                                                                        |
| ------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| `<from>..<to>`            | The commits to replay, as git reads a range. Only first-parent commits are replayed.                                |
| `--last <N>`              | The last N first-parent commits of HEAD, in place of a range.                                                       |
| `-c`, `--config`          | A `cigen.yml` or `.cigen/` to apply to every commit, in place of each commit's own.                                 |
| `--repo <dir>`            | The repository to replay. Default: the current directory.                                                           |
| `--workflow <name>`       | Replay only this workflow, whatever its triggers. Repeat it for several.                                            |
| `--expiry-days <DAYS>`    | Expire a pass after this many days (GitHub: unused; CircleCI: from its save). Default: 7 on GitHub, 15 on CircleCI. |
| `--no-expiry`             | Never expire a pass.                                                                                                |
| `--no-resolve`            | Don't resolve floating Rust channels or Node versions: treat `stable` or `22` as never changing (overstates skips). |
| `--assume-fixed-images`   | Treat image tags (`rust:latest`) and action refs (`@v4`) as never changing, for the upper bound (overstates skips). |
| `--assume-fixed-commands` | Treat command inputs' output as never changing, for the upper bound.                                                |
| `--durations <file>`      | Average minutes per run, by job (`{"test": 12, "docs": 3}`), to estimate CI minutes saved.                          |
| `--records <file>`        | Write each commit's result to the file as a JSON line as soon as it's replayed.                                     |
| `--commits`               | List every commit with the jobs it ran and skipped (text output).                                                   |
| `--format text\|json`     | Text (the default) or JSON.                                                                                         |

With `--durations`, minutes are counted only for the jobs in the file; the others are named in the output
(`minutes_unknown` in JSON) rather than guessed.

## JSON

`--format json` prints one object. Every field of the model is in it, so a number is never shown without its
assumptions:

```json
{
  "estimate": true,
  "model": {
    "assume_pass": true,
    "branch": "first-parent",
    "replayed_branch": "main",
    "expiry_days": 7,
    "workflows": null,
    "config": "per-commit",
    "resolve_channels": true,
    "assume_fixed_images": false,
    "assume_fixed_commands": false,
    "floating_channels": ["rust stable"],
    "notes": [
      "every commit counts as a push of its own; CI runs only on the last commit of each push, so a branch pushed several commits at a time skips less than this says.",
      "…"
    ]
  },
  "range": { "from": "fea7ca1639…", "to": "969a3f3374…", "commits": 5 },
  "commits": [
    {
      "sha": "cd706ae58b…",
      "date": "2026-01-04T00:00:00Z",
      "subject": "Update serde",
      "ran": ["audit", "docs", "test"],
      "skipped": []
    }
  ],
  "jobs": {
    "test": {
      "ran": 3,
      "skipped": 2,
      "skip_rate": 0.4,
      "always_runs": false,
      "minutes_per_run": 12.0
    }
  },
  "totals": {
    "job_runs": 15,
    "ran": 11,
    "skipped": 4,
    "skip_rate": 0.26666666666666666,
    "minutes_total": 85.0,
    "minutes_saved": 30.0
  }
}
```

`expiry_days` is `null` with `--no-expiry`, `workflows` is `null` when every workflow that runs on each push is
replayed, `replayed_branch` is `null` when git can't name the branch, and `config` is `per-commit` or the path given
with `--config`. `resolve_channels` is `false` with `--no-resolve`, `assume_fixed_images` is `true` with
`--assume-fixed-images`, `assume_fixed_commands` is `true` with `--assume-fixed-commands`, and `floating_channels` lists
the floating channels the replay met, as `<toolchain> <channel>` (left out when there are none). When a job counted has
[trusted or set-aside steps](/docs/inputs/#trusting-a-step), `trusted` lists them by job (as config key paths),
`totals` gives `trusted_steps` and `trusted_jobs`, and the text summary says how many skips rest on the config's word
that each step's effects are covered by the job's inputs. A commit can also carry
`no_config: true`, a `config_error`, a `module_error` (counted, every job as ran), `no_github: true` or `hash_errors`
(each with its `job` and `error`), and `hashes` maps each run replay hashed to its hash at that commit. That's the hash
`cigen hash` prints for it there (`--matrix` with its entry for a matrix instance) unless the run has an image by tag
(its own, a container's or a service's), an action by tag or branch, or a floating Rust channel or loose Node version:
those go in as replay models them (above), not as a live `cigen hash` resolves them today, so such a run's hash differs
from it. A job that can't always skip has `always_runs_because`, the reasons, and `always_runs: true` when it could skip
at no commit, a job whose hash holds a value used once included, in every mode; under the planner, `ran_for` and
`skipped_while` name the jobs it ran with or skipped beside; and a matrix job has `entries`, its runs per push.
`left_out`, when present, maps each workflow left out to why.
