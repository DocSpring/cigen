### CircleCI

- `when_skipped:` works on CircleCI. When the setup job skips a job on its pass, it adds the job's stand-in,
  `cigen_skipped_<job>`, in the job's place, with the job's executor, environment and `context`. A job that waits for
  the skipped job waits for the stand-in, and the gate checks it. A pipeline whose plan fails, or that runs every job,
  runs no stand-in (#573).
