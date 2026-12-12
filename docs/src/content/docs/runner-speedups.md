---
title: Runner speedups
description: Machine settings cigen applies first thing on GitHub-hosted Linux runners, so checkouts, deletes, apt-get update and some Docker builds run faster.
---

GitHub throws its hosted runners away after every job, so several defaults that protect a long-lived server only cost
time there. cigen (unreleased, on main) turns them off in each GitHub job's first step. That step runs before the
checkout, so the checkout is faster too. The ideas come from
[lockyer-labs/github-actions-hacks](https://github.com/lockyer-labs/github-actions-hacks) (MIT). cigen applies them
itself, only in the jobs where they help, and runs none of that repository's actions.

| Speedup           | What it does                                                                                        | On by default                                               |
| ----------------- | --------------------------------------------------------------------------------------------------- | ----------------------------------------------------------- |
| `nodiscard`       | Remounts `/` without online discard, so deleting a file sends no TRIM request to the disk           | Yes                                                         |
| `git`             | `git config --system checkout.workers 0`: git writes a checkout's files with one worker per CPU     | Yes                                                         |
| `apt`             | `apt-get update` skips translations, package list diffs, AppStream metadata and `command-not-found` | Yes                                                         |
| `docker`          | Restarts Docker with overlay `metacopy`, so a `chown -R` layer copies metadata rather than files    | In a job whose steps use Docker and that has no `services:` |
| `docker_ram_disk` | Moves Docker's data to a RAM disk of the size you give, with the restart                            | No                                                          |

## Where it runs

The step runs only on GitHub's own machines (`runner.environment == 'github-hosted'`) and only on Linux. On
self-hosted, macOS and Windows runners it does nothing. A job with `container:` gets no step, because its steps run
inside the container, which has neither the host's `sudo` nor its Docker. The step has `continue-on-error: true`, so a
setting that fails never fails the job.

The Docker restart stops every running container. That would stop a job's `services:` containers, which start before
any step, so a job with services never gets it. It also needs a step that uses Docker (a `run:` that names `docker`,
`docker compose` or `docker-compose`, or a `docker/` action): the restart costs about 0.5 s on x64 and 2.5 s on arm64
([run](https://github.com/cigen-dev/runner-speedups-probe/actions/runs/48871060637)). A job whose Docker use cigen
can't see, such as a script that runs `docker`, gets the restart when the job's own `runner_speedups` sets
`docker: true` or `docker_ram_disk`.

In a job that can skip, the restart runs in a step of its own, "Speed up Docker", right after the skip check
(unreleased, on main). A job that finds its earlier pass skips it, so only a job that runs its steps pays for the
restart. The other settings stay in the first step: `git` must be set before the checkout.

When a job asks for Docker's speedups that way and can't have them (it has
`services:`, a `container:` or a runner that isn't Linux), `cigen generate` warns (`runner_speedups_docker`).

The settings change how fast a job runs, never what it does, so they aren't part of any job's hash. Turning one on or
off doesn't rerun a job, and a job with the step skips as it would without it.

## Turning them off

`runner_speedups:` goes at the top level, on a workflow or on a job. `false` turns every speedup off, and a mapping
changes only the speedups it names. A workflow's setting changes the top level's, and a job's changes its workflow's.

```yaml
# cigen.yml
provider: github
# No apt settings in any job.
runner_speedups: { apt: false }
workflows:
  ci:
    jobs:
      images:
        image: ubuntu-latest
        inputs: ['Dockerfile']
        # This job's images fit in memory: Docker's data on an 8 GB RAM disk.
        runner_speedups: { docker_ram_disk: 8g }
        steps:
          - run: docker build .
      legacy:
        image: ubuntu-latest
        inputs: ['legacy/**']
        runner_speedups: false
        steps:
          - run: legacy/test.sh
```

`docker_ram_disk` takes a size `tmpfs` accepts: a number with `k`, `m` or `g` after it, or a percentage of memory
(`50%`). Zero is refused, since `tmpfs` reads it as no limit. Docker and the job then share the runner's memory, so
turn it on only when the images and build layers fit with room to spare. GitHub's standard Linux runners have 16 GB.

Images Docker already has stay in its old data directory. That includes the image of an action that runs from a
`Dockerfile`, which GitHub builds while it sets up the job, before any step. With the RAM disk that action's step
can't find its image and fails, so leave `docker_ram_disk` off in a job that uses one.

## What they save

Measured on GitHub-hosted `ubuntu-24.04` and `ubuntu-24.04-arm` runners. Each job measured every setting on and off,
and the order alternated between jobs ([run](https://github.com/cigen-dev/runner-speedups-probe/actions/runs/48871060637)):

| Measure, in seconds                                                                 | x64 off → on                                  | arm64 off → on      |
| ----------------------------------------------------------------------------------- | --------------------------------------------- | ------------------- |
| The step itself, without Docker                                                     | 0.03–0.04                                     | 0.03–0.05           |
| Writing the Linux kernel's checkout                                                 | 5.9–7.9 → 3.2–4.3                             | 5.9–7.9 → 3.3–4.9   |
| Deleting 100,000 files of 8 KB                                                      | AWS: 0.87–0.89 → 0.86–0.88; Azure: 14.4 → 2.3 | 4.3–20.2 → 1.1–1.5  |
| `apt-get update` from empty package lists                                           | 8.1–10.5 → 5.4–7.1                            | 8.3–16.5 → 8.8–10.8 |
| A Docker layer running `chown -R` and `chmod -R` over `node:24`'s `/usr` and `/opt` | 13.1–22.4 → 4.5–8.7                           | 14.5–27.1 → 4.5–6.8 |

The same `ubuntu-24.04` label lands on Azure and on AWS machines, and discard only costs time on Azure's network disks.
[github-actions-hacks' README](https://github.com/lockyer-labs/github-actions-hacks#readme) has more measurements, such as up to 10.4× faster deletes on Azure x64 and up to 2.2×
faster Docker builds with the RAM disk on AWS x64.

## What it costs in the workflow

The script is written once, in the workflow's `env:` as `CIGEN_SPEEDUPS` (about 1 KB on one line), and each job's
step runs it with `eval "$CIGEN_SPEEDUPS"`. GitHub lists a workflow's `env:` in each step's log, so the script shows
there as one line. A job's step adds about 160 bytes to the workflow.
GitHub refuses a workflow file over 512,000 bytes. With the step a workflow fits 524 plain jobs, or 142 planned ones.
Without it, 631 and 149 fit, so `runner_speedups: false` wins that room back.
