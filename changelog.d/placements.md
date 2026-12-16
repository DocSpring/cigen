### Config

- A job's `placements:` gives it other forms, each under a placement's name: another resource class, other `needs`,
  `after` or `steps`. The top level's `placements: { command, force_default }` says how they're chosen. `generate`
  writes each form as a job definition of its own, `<job>__<placement>`, and `cigen hash --placement` hashes it.
  A form's hash isn't the job's, so a pass under one never skips the other, and it takes in the job's own `needs` as
  well as the form's (#863).
- The CircleCI setup job runs the `placements: { command }` script and puts each job it places in its form. A
  command that fails or prints nonsense leaves the jobs as written, with a warning. The `force_default` pipeline
  parameter runs every job as written. A job with `when_placed:` runs only when a job was placed under one of its
  placements, and gets their names in `CIGEN_PLACED_JOBS`.
