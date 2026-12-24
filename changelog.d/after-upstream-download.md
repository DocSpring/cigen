### Skipping

- Under `skip: planner`, a job that downloads an artifact (through `actions/download-artifact`, another action or an
  expanded step) from a job it reaches only across another job's `after:` now
  runs that job with it. Before, the plan could skip the uploader while the downloader ran, and a download with
  `continue-on-error`, a `pattern` or no name passed on nothing (#1004).
