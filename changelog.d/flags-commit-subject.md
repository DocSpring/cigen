### CircleCI

- Commit flags: `flags: { run_all: { subject: '[run all]', effect: rerun }, extra: { subject: '[extra]' } }` and a job's
  `run_if_flag`. The setup job reads the commit's subject with `cigen flags` (never through the shell or a `<< >>`
  value): a set flag runs the jobs waiting for it, and `effect: rerun` runs every job and still records its pass. A flag
  can't make a job skip. A pull request from a fork ignores flags unless one says `forks: true`.

### Commands

- `cigen flags --out <dir>` reads the checked-out commit's flags for a CircleCI setup job.
- `cigen plan --circleci-continue --flags-dir <dir>` leaves out the jobs waiting for a flag that isn't set.
