### Skipping

- `cigen generate` warns (`GITHUB_ARTIFACT_FROM_SKIPPING_JOB`) when a job has an `actions/download-artifact` step and a
  job it needs, directly or through other jobs, checks its own pass in the job (`skip: in_job`, or a job the planner
  leaves out): when that job skips its steps it uploads nothing, and the download finds nothing. Let the planner plan
  it (`skip: planner`), which runs every job a running job needs. A download in a script (`gh run download`) goes
  unseen.

### Commands

- `cigen replay` models each workflow's own skip mode. In a `skip: planner` workflow a job that passed before counts as
  ran when a job that needs it runs, or one the planner leaves out needs it, as the planner runs it; before, replay
  counted it as skipped, as under `skip: in_job`. That holds for jobs in a subdirectory or a stage, and for a job
  replay leaves out for its `if:`, which the planner plans whatever that `if:` says about the push: replay takes such
  a job as never running, so never passing, and the planner runs it and its needs on every push. Replay estimates for
  planner workflows drop to match.

- `cigen replay` reads a job's `if:` as GitHub would on a push to the replayed branch, and counts a job whose condition
  holds on every push (`github.event_name != 'pull_request'`, `!github.event.pull_request.head.repo.fork`). Before, it
  left out every job with an `if:`. One that's false on a push, or that depends on what replay can't tell
  (`github.actor`, a job's outputs, `vars`), is still left out and listed with why. A cigen `matrix:` job's `if:` is
  read per instance, with the instance's values filled in.
