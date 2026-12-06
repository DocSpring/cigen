### Skipping

- GitHub only: a job that downloads artifacts records its pass only when each job it waits for that checks its own
  pass in the job (`skip: in_job`, or a job the planner leaves out) ran its steps (#273). Such a job says so in a
  `cigen_ran` output. Before, it could find its pass, skip its steps and upload nothing, and a `continue-on-error`
  download let the downloader pass on nothing, so the next push skipped it. Under the planner the gate checks every
  such job the downloader waits for; a downloader checking its own pass in the job reads only the jobs it needs
  directly. A downloader behind such a job it can't read (a GitHub matrix, or one it reaches only through another
  job) never records, and `GITHUB_ARTIFACT_FROM_SKIPPING_JOB` warns about it.
