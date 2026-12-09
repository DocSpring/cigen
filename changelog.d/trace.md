### Commands

- `cigen trace <run>` writes a GitHub Actions run's jobs and steps as a Chrome trace, to open in Perfetto or
  `chrome://tracing`: a track per job with its queue wait and its steps, and the critical path the run's end waited
  for, through the workflow's `needs`. It reads public repositories without a token; set `GH_TOKEN` for a private one.
