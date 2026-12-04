---
title: What skipping CI jobs would save on Bootstrap
description:
  We replayed 100 of Bootstrap's commits through cigen. About 44% of the runner time was for jobs whose inputs had
  already passed. What that's worth in billed minutes depends on GitHub's per-job rounding.
published: 2026-12-04
draft: true
---

cigen's job is to skip CI jobs whose inputs already passed. The question people ask first is what that's worth. We tried
to answer it on a real project, Bootstrap, whose CI is public, and the answer turned out to depend as much on how GitHub
bills as on how often jobs skip.

## The estimate

We converted the seven Bootstrap workflows that run on pushes and pull requests (CodeQL, cspell, CSS, docs, JS tests,
lint and bundlewatch) to a cigen config, then ran `cigen replay --last 100` over the 100 commits from 30 October to 1
December 2026. Replay walks git history, hashes every job's inputs at each commit, and counts a job as skipped when its
hash already passed earlier in the window.

It's an estimate from git history, not a measurement of real runs. It assumes every run passed, it doesn't model
triggers or pull request branches, and it expires a pass after 7 idle days, as the GitHub Actions cache does.
`cigen replay` isn't in a release yet.

| Job         | Ran | Skipped | Median duration |
| ----------- | --: | ------: | --------------: |
| CodeQL      |  36 |      64 |             74s |
| JS tests    |  37 |      63 |             68s |
| CSS         |  53 |      47 |             80s |
| bundlewatch |  67 |      33 |             31s |
| cspell      |  78 |      22 |              8s |
| docs        |  91 |       9 |             42s |
| lint        |  93 |       7 |             32s |

245 of 700 job runs skip, 35%. The durations come from Bootstrap's Actions history, the last 30 successful runs of each
workflow in the same window. Weighted by duration, the skipped runs are about 243 of 558 runner-minutes, 44%, because
the jobs that skip most (CodeQL, JS tests, CSS) are also the slowest.

## What that's worth on a GitHub bill

Bootstrap is a public repository, and GitHub doesn't charge for standard hosted runners in public repositories, so
Bootstrap pays nothing either way. For the money question, pretend it's private and on Linux 2-core runners, which cost
$0.006 a minute ([runner pricing](https://docs.github.com/en/billing/reference/actions-runner-pricing)).

GitHub rounds each job up to a whole minute. The 8-second cspell job bills a minute, and so do bundlewatch, docs and
lint. Rounding each sampled run up, the seven jobs average about 10.2 billed minutes per commit, so 100 commits bill
about 1,020 minutes, or $6.12.

How much of that skipping saves depends on whether a skipped job starts at all:

- **Today, cigen's skipped job still starts.** On GitHub Actions it takes a runner, checks out, installs cigen, hashes
  its inputs and finds a pass. If that fits inside a minute (we haven't measured it yet), a skipped run still bills one
  minute. The four 1-minute jobs save nothing billed; the three 2-minute jobs save one minute a skip. That's about 184
  minutes of 1,020, 18%, or $1.10.
- **With a planner job, skipped jobs never start.** One job hashes everything up front, and jobs that already passed
  never take a runner. Then every skipped run saves its whole billed time: about 429 minutes, 42%, or $2.57. The planner
  is [next on the roadmap](/docs/roadmap/).

## What this says, and what it doesn't

The dollar figures are small because Bootstrap's jobs are short. They scale with job length: a skip rate like CodeQL's
on a job that runs for 20 minutes saves 20 billed minutes a skip, and the rounding stops mattering. Whether your jobs
skip that often depends on how your repository changes. Bootstrap's docs and lint jobs read most of the repository, so
they almost never skip, while CodeQL and the JS tests only read the JavaScript.

The time matters even when the minutes are free. Every skipped job is a runner that a queued job could have had and a
check nobody waits for, and that's the part that applies to Bootstrap as it is.

The numbers come from replaying history. Real runs fail, rerun and land on branches, which replay doesn't model, so
treat 44% as an estimate for this window, not a promise. The method is written down so you can check it: the config, the
replay command, and the durations from the Actions API.
