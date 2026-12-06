### Skipping

- Under `skip: planner`, the gate no longer records a planned job that downloads artifacts from a job it waits for,
  directly or not, that the planner leaves out and that checks its own pass in the job (`skip: in_job`, a GitHub
  matrix...) (#273). That job may have skipped its steps and uploaded nothing, and a `continue-on-error` download let
  the downloader pass on nothing, so the next push skipped it. Such a job now does its work on every push;
  `GITHUB_ARTIFACT_FROM_SKIPPING_JOB` still warns about it.
