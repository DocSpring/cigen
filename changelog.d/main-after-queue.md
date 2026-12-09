### Skipping

- Under a GitHub merge queue, a `skip: planner` workflow no longer runs a third time on `main` the jobs its merge group
  just passed. The merge group's gate uploads `cigen-passes-<attempt>`, and the push of that commit to the default
  branch finds the run through the Actions API, skips each job listed with exactly its planned hash, and records it.
  Anything uncertain runs the jobs, and so does a job that reads more of the `github` context than what every event
  shares (its commit, repository and run), reads the checked-out branch through git (`git branch --show-current`), or
  needs one that does: a step only on `push` still runs on `main`. A module's own cache-save condition doesn't count.
  The plan job gets `actions: read` in its own `permissions` block.
- Under a merge queue (the default `on:` includes `merge_group`), a simple `skip: planner` job takes about 3,240 bytes
  of the workflow file, a little less than without one (about 3,300): the gate's record steps write the merge group's
  passes list, and each pass's cache save reads its record step's result. `cigen generate` warns from about 140 such
  jobs and refuses from 156, against GitHub's 512,000-byte limit, saying to split the jobs into more than one workflow.

### Commands

- `cigen plan --github-queue-run` finds the merge group run that tested the pushed commit; `--github-decide` takes
  `--queue-passes` and `--queue-run`, and `--hash` no longer needs `--store-url`. With no `--hash`, `--github-decide`
  reads the jobs' hashes from `$RUNNER_TEMP/cigen/plan-hashes`, which `--github-hashes` writes in the same job.

### Config

- `cigen validate` refuses an upload named `cigen-passes-…`, which the merge group's gate uses.
