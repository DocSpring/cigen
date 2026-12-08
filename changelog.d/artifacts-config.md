### Config

- A job's `artifacts:` still generates nothing, but validate now refuses what can't be kept with the job's pass once
  a skipped job's outputs are restored for the jobs that need it: an artifact's `retention` (the outputs expire with
  the pass), `artifacts:` in a config with a `pass_store`, and `artifacts:` on a matrix job (`invalid_artifacts`). Each
  error names the fix.
