### Skipping

- GitHub only: a job with a download that may pass on nothing (`continue-on-error`, an `if`, a `pattern`...) records
  its pass only when each job it waits for that checks its own pass in the job (`skip: in_job`, or a job the planner
  leaves out) ran its steps (#273). So does an empty `name` (which downloads every artifact and passes on none), and a
  job with a command or a `parallel:` group, which may hold such a download. A download of a named artifact with none
  of those fails when it's missing, so it records as before. Such a job says so in a
  `cigen_ran` output. Before, it could find its pass, skip its steps and upload nothing, and a `continue-on-error`
  download let the downloader pass on nothing, so the next push skipped it. Under the planner the gate checks every
  such job the downloader waits for; a downloader checking its own pass in the job reads only the jobs it needs
  directly. Such a downloader behind a job it can't read (a GitHub matrix, or one it reaches only through another
  job) never records, and `GITHUB_ARTIFACT_FROM_SKIPPING_JOB` warns about it. Any action but a few that never upload
  (`actions/checkout`, `actions/cache`, `actions/setup-*`) counts as one that may upload.
