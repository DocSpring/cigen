### Skipping

- Under a GitHub merge queue, a `skip: planner` workflow no longer runs a third time on `main` the jobs its merge group
  just passed. The merge group's gate uploads `cigen-passes-<attempt>`, and the push of that commit to the default
  branch finds the run through the Actions API, skips each job listed with exactly its planned hash, and records it.
  Anything uncertain runs the jobs, and so does a job that reads more of the `github` context than what every event
  shares (its commit, repository and run), reads the checked-out branch through git (`git branch --show-current`), or
  needs one that does: a step only on `push` still runs on `main`. A module's own cache-save condition doesn't count.
  The plan job gets `actions: read` in its own `permissions` block.
- Under a merge queue (the default `on:` includes `merge_group`), each `skip: planner` job now takes about 750 bytes
  more of the workflow file: a simple planned job about 4,050 bytes rather than 3,300. `cigen generate` warns from about
  112 such jobs (was 138) and refuses from 125 (was 154), against GitHub's 512,000-byte limit, saying to split the jobs
  into more than one workflow.

### Commands

- `cigen plan --github-queue-run` finds the merge group run that tested the pushed commit; `--github-decide` takes
  `--queue-passes` and `--queue-run`, and `--hash` no longer needs `--store-url`.

### Config

- `cigen validate` refuses an upload named `cigen-passes-…`, which the merge group's gate uses.
