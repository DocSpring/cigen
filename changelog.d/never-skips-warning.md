### Skipping

- `cigen validate` warns for each job that can never skip, with the reason `cigen explain` gives and what to change
  (code `job_never_skips`): a step in a directory cigen can't place, a need that always runs, or a hash used once because
  the job depends on something cigen can't hash, such as a local action that runs a script through its action path.
  Every such value is named; a job that inherits one from a job it needs names that job. Jobs that never skip by design
  (no `inputs`, `always_run`, the `cigen_install` job) get no warning.
- `cigen replay` counts a job whose hash holds a value used once as always running (`always_runs: true`, with the
  reason), as CI does, in every mode: it ran on every commit, and replay used to report `always_runs: false`.
