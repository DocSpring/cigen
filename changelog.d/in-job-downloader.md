### Skipping

- A job that checks its own pass in the job (`skip: in_job`) and downloads artifacts no longer records its pass when it
  waits, directly or not, for a job that also checks its own pass in the job (#279). That job may have found its pass,
  skipped its steps and uploaded nothing, and a `continue-on-error` download let the downloader pass on nothing, so the
  next run skipped it. Such a downloader now does its work on every run; `GITHUB_ARTIFACT_FROM_SKIPPING_JOB` still
  warns about it.
