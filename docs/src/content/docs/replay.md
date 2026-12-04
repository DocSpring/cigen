---
title: Estimate skipping
description: cigen replay estimates how many job runs cigen would have skipped over a project's git history, with no CI.
---

`cigen replay` walks a project's git history and works out, commit by commit, which jobs cigen would have run and which
it would have skipped. It needs no CI and changes nothing: each commit is checked out in a temporary worktree, which is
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
3. Hashes every job exactly as [`cigen hash --job`](/docs/cli/#cigen-hash) does in CI, with the job's declared inputs and
   everything cigen [derives](/docs/inputs/#derived-inputs): lockfiles, toolchain pins, files the steps name, the files
   its modules contribute, the job's definition, and the hashes of the jobs it `needs`. So a job reruns when a job it
   needs would have run, as in CI.
4. Counts the job as **skipped** if a run of the same job with the same hash already passed on an earlier commit of the
   replay and its marker hasn't expired; otherwise as **ran**.

For this config, over five commits:

```yaml
# cigen.yml
provider: github
workflows:
  ci:
    jobs:
      test:
        image: rust:latest
        inputs: ['src/**', 'tests/**']
        steps:
          - run: cargo test --locked
      docs:
        image: node:24
        inputs: ['docs/**']
        steps:
          - run: npm run docs
      audit:
        image: rust:latest
        steps:
          - run: cargo audit
```

```text
$ cigen replay --last 5 --commits --durations durations.json
cigen replay: an estimate from git history, not a measurement.
Model: every run passed; a job skips when its hash already ran on an earlier commit of this replay; first-parent history of one branch; a pass expires after 7 days unused (by commit date).
Note: workflow triggers (`on:`) aren't modelled: every replayed workflow runs on every commit.
Note: a matrix job counts once per commit, as one job id.
Note: pull requests aren't modelled: in CI they can also reuse the branch's passes.
Config: each commit's own
Workflows: all (use --workflow to choose)
Commits: 5

615812012b 2026-01-01 Add the parser: ran audit, docs, test; skipped nothing
76fca80472 2026-01-02 Fix a typo in the README: ran audit; skipped docs, test
b7c0e0c390 2026-01-03 Handle empty input: ran audit, test; skipped docs
df2ea18bc3 2026-01-04 Update serde: ran audit, docs, test; skipped nothing
408a909d43 2026-01-05 Document the parser: ran audit, docs; skipped test

job       ran  skipped  skip rate
audit       5        0         0%  (no inputs: always runs)
docs        3        2        40%
test        3        2        40%

Skipped 4 of 15 job runs (26.7%).
Estimated CI minutes saved: 30 of 85.
```

"Update serde" changed only `Cargo.lock`, which no job lists in its `inputs`, and both jobs still ran: the lockfile is a
derived input. `audit` has no `inputs`, so CI never skips it, and neither does the replay.

## The model

Everything the estimate assumes:

- **Every run passed.** Replay reads no CI history, so it can't know which runs failed. A failed run records no pass in
  real CI, so a project with failures skips less than the estimate says.
- **One branch, first-parent history.** It models pushes to one branch, such as `main`, one commit at a time. Commits
  that came in on a merged branch aren't replayed. Pull requests aren't modelled; in CI they can also reuse the branch's
  passes.
- **Passes expire after 7 days unused**, measured by commit date, as GitHub's cache evicts entries nobody has read for 7
  days. A hit refreshes the marker. `--no-expiry` turns this off.
- **Triggers aren't modelled.** Every replayed workflow counts on every commit, including workflows that only run on
  tags or on some paths. Use `--workflow` to pick the workflows that run on every push.
- **A matrix job counts once** per commit, as one job id, not once per combination.
- **The first commit runs everything**: there are no passes yet, as when a project starts using cigen.
- **The hash comes from the cigen you run.** Its version is part of every hash, so it's the same for the whole replay.

## Trying cigen on a project that doesn't use it yet

A project that has never used cigen has no config in its history. Write one, keep it outside the repository's history
(or uncommitted), and pass it with `--config`. Replay then applies that config to every commit and hashes each commit's
own files:

```sh
cigen replay --last 200 --config ../my-cigen.yml --workflow ci --durations ../durations.json
```

Without `--config`, replay uses each commit's own config. A commit with no config is listed with `no_config` and left out
of the counts. A commit whose config this version of cigen can't load (often one written for an older version, before
the schema became strict) is listed with `config_error` and left out too; the text output shows the first error.

## Options

| Option                | What it does                                                                               |
| --------------------- | ------------------------------------------------------------------------------------------ |
| `<from>..<to>`        | The commits to replay, as git reads a range. Only first-parent commits are replayed.       |
| `--last <N>`          | The last N first-parent commits of HEAD, in place of a range.                              |
| `-c`, `--config`      | A `cigen.yml` or `.cigen/` to apply to every commit, in place of each commit's own.        |
| `--repo <dir>`        | The repository to replay. Default: the current directory.                                  |
| `--workflow <name>`   | Replay only this workflow. Repeat it for several.                                          |
| `--no-expiry`         | Never expire a pass.                                                                       |
| `--durations <file>`  | Average minutes per run, by job (`{"test": 12, "docs": 3}`), to estimate CI minutes saved. |
| `--commits`           | List every commit with the jobs it ran and skipped (text output).                          |
| `--format text\|json` | Text (the default) or JSON.                                                                |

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
    "expiry_days": 7,
    "workflows": null,
    "config": "per-commit",
    "notes": [
      "workflow triggers (`on:`) aren't modelled: every replayed workflow runs on every commit."
    ]
  },
  "range": { "from": "615812012b…", "to": "408a909d43…", "commits": 5 },
  "commits": [
    {
      "sha": "df2ea18bc3…",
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

`expiry_days` is `null` with `--no-expiry`, `workflows` is `null` when every workflow is replayed, and `config` is
`per-commit` or the path given with `--config`. A commit can also carry `no_config: true` or a `config_error`.
