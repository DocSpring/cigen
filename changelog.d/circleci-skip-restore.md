### CircleCI

- A job with `artifacts:` can now skip on its pass while a job that needs it runs. The job that needs it restores the
  outputs from the entry saved beside that pass, from its own branch or the default branch. If the entry has expired,
  the job fails and names the fix: rerun with the pipeline parameter `skip_cache` set to `true`, or push a commit with
  a commit flag whose effect is `rerun`.
