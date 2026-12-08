### Config

- `cigen validate` refuses what a job's `artifacts:` can't keep with its pass: an artifact's `retention` (the outputs expire with
  the pass), `artifacts:` in a config with a `pass_store`, and `artifacts:` on a matrix job (`invalid_artifacts`). Each
  error names the fix.
