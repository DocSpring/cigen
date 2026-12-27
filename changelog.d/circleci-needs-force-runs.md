### CircleCI

- `cigen validate` warns (`needs_force_runs`) when a job that always runs, such as a status job with `skip: false`,
  lists a job with `inputs` in `needs` and takes nothing from it. CircleCI's plan keeps every job a staying job
  requires, so the needed job ran on every pipeline, even after a pass. The warning suggests `after`, and
  `cigen explain` on the needed job names the job that keeps it running.
