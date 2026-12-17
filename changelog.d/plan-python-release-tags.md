### Skipping

- A planned job that installs Python or uv hashes the release its plan hashed, and skips when its inputs haven't
  changed. Until now the plan handed the release on as `v3.12.8`, which the job hashed in place of `3.12.8`: its hash never
  matched the plan's, so it ran on every commit with a warning to report a cigen bug.
