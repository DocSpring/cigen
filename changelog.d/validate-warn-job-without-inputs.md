### Skipping

- `cigen validate` warns about a job without `inputs` in a workflow where other jobs have them
  (`job_without_inputs`): it runs on every commit while the jobs around it skip. The warning says to give it
  `inputs`, or to set `skip: false` on it, a new value that says it runs every time on purpose and changes nothing
  that's generated. `skip: false` is refused on a job with `inputs`, where `always_run: true` does that.
