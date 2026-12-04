---
title: How skipping works
description: How a job's hash becomes a skip on GitHub Actions, the rules it follows, and its limits today.
---

Skipping rests on one rule: **a job may skip only when everything its result depends on is exactly what it was when it
last passed.** cigen hashes that state (the job's [inputs](/docs/inputs/), declared and derived), and keeps a record of
each hash that passed.

## On GitHub Actions

Every job with `inputs` gets four steps after its checkout:

1. **Compute source hash.** `cigen hash --job <id>` hashes the job's inputs and writes the result to a step output.
2. **Restore skip cache.** `actions/cache` looks for the exact key `job-skip-<os>-<job>-<hash>`. Only an exact match
   counts.
3. **Skip job (cached).** On a hit, every remaining step is skipped and the job ends green.
4. **Record job completion.** If every step passed, a marker is saved under that key, so the next run with the same
   hash skips.

The generated steps look like this (trimmed):

```yaml
# generated: .github/workflows/ci.yml
- name: Compute source hash
  id: compute_hash
  run: ./.cigen/bin/cigen hash --job test --output job_hash
- name: Restore skip cache
  id: job_skip_cache
  uses: actions/cache@v4
  with:
    path: .cigen/skip-cache/test
    key: job-skip-${{ runner.os }}-test-${{ steps.compute_hash.outputs.job_hash }}
- name: Skip job (cached)
  if: steps.job_skip_cache.outputs.cache-hit == 'true'
  run: echo 'Job cache hit; skipping remaining steps.' && exit 0
- run: cargo test
  if: steps.job_skip_cache.outputs.cache-hit != 'true'
```

The hash step finds a `cigen.yml` or `.cigen/` config by itself. For a config with any other name, such as
`cigen generate --config ci.yml`, it passes `--config ci.yml`.

## The rules

These behaviours are covered by end-to-end tests that run generated workflows in a GitHub Actions simulator:

- An unchanged tree skips.
- A changed input, or a changed job definition, runs.
- A failed job records no pass, so the next run tries again.
- A pull request reuses passes recorded on `main`, but `main` can't reuse a pull request's.
- A pass expires after 7 days without use.

## Limits today

- **A skipped job still starts.** Skipping happens step by step inside a running job, so it still takes a runner and a
  checkout. A planner job that decides before any job starts is [planned](/docs/roadmap/).
- **The hash step needs a cigen binary at `./.cigen/bin/cigen`.** cigen's own CI builds one; other repositories have
  nothing that installs it yet.
- **Cache limits.** Markers live in the GitHub Actions cache, so they inherit its rules: scoped by branch, evicted after
  7 days unused, one lookup per job.
- **Forcing a rerun** means deleting the job's cache entries, such as with
  `gh cache delete --all` or by key prefix `job-skip-`.
- **Under `act`**, the restore step is turned off, so every job runs.

## On CircleCI

The CircleCI provider generates a setup workflow that hashes every job, looks for job-status markers in the CircleCI cache,
and continues with only the jobs that need to run. Its setup job can't run end to end yet: it calls a form of
`cigen generate` the CLI doesn't have, on an image without cigen.

## Where it's going

Pass records will be pluggable: the GitHub Actions cache by default, self-hosted stores such as Redis or S3, and a free
hosted store on VisualCI that is visible across branches and never evicted. If a store can't be reached, every job runs:
skipping must never fail or block a build. See the [roadmap](/docs/roadmap/).
