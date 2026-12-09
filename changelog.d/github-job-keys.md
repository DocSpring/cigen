### Config

- A key in a job's `github:` block that GitHub doesn't allow on a job with steps is a config error,
  `unknown_github_job_key`, naming the job and the key (#536). Before, cigen passed it through and GitHub refused the
  whole workflow file, failing every job in it. A cigen key in the wrong block (`github: { checkout: ... }`) is told to
  move out to the job.
