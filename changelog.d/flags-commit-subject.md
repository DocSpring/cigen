### CircleCI

- Commit flags: `flags: { run_all: { subject: '[run all]', effect: rerun }, extra: { subject: '[extra]' } }` and a job's
  `run_if_flag`. The setup job reads the first line of the commit's message with `cigen flags` (never through the shell
  or a `<< >>` value): a set flag runs the jobs waiting for it, and `effect: rerun` runs every job again (except those
  waiting for another flag) and still records its pass. A flag can't make a job skip. A pull request from a fork
  ignores flags unless one says `forks: true`. A job waiting for a flag runs only when the flag was read and set: if
  `cigen flags` fails, or the plan fails after a flag switched jobs on, the other jobs run from `.circleci/ungated.yml`,
  and the setup job and `cigen_gate` fail, saying so. Generated files older than `.cigen/` stop the setup job before
  any job runs, saying to run `cigen generate` and push. Without `.circleci/ungated.yml` only part of that drift is
  caught: a job removed from `.cigen/` or taken off its flag still runs from the old `main.yml`, though a job `.cigen/`
  gates never does.

### Commands

- `cigen flags --out <dir>` reads the checked-out commit's flags for a CircleCI setup job.
- `cigen flags` writes `off` and `gated` lists, each ending with a `# end` line.
- `cigen plan --circleci-continue --flags-dir <dir>` leaves out the jobs waiting for a flag that isn't set. It refuses
  a flags directory it can't read whole, an `off` list naming a job that doesn't wait for a flag, and a `main.yml`
  older than `.cigen/` whose gated jobs aren't the ones the lists name.
