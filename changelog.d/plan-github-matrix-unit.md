### Skipping

- Under `skip: planner`, a job that runs GitHub's own matrix (`github: { strategy: { matrix } }`) is planned as one
  unit. The planner skips the whole job, with no runner for any entry, when every entry passed at the same inputs,
  needs and `strategy` block. The gate records that pass only when the job succeeded and, for a job with
  modules or action refs, every entry installed what its hash covered. When the job runs, each entry
  still skips its steps on its own pass. A matrix from an expression, one with `continue-on-error`, or one whose
  runner, container, image or services read `matrix` is still left out.

### Commands

- `cigen hash --job <matrix job>` without `--matrix` prints the job's unit hash. `--unit-output <name>` writes it from
  an entry's hash step, and `--expect-unit` compares it with the plan.
