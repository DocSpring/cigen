### Skipping

- GitHub only: the same rule for a downloader that checks its own pass in the job (#279, #280): it records only when
  the jobs it downloads from ran their steps, so an unchanged push skips it with them, and a run on an empty download
  records nothing. A job that uploads nothing doesn't count, nor does one that runs only on `failure()` or
  `cancelled()`. The gate writes no record step for a planned job it can never record.
- GitHub only: #273's fix (unreleased) left a planned downloader behind such a job never recording, so the next push ran
  it while that job skipped, and a plain download failed; it now records when that job ran. And the plan runs the
  jobs behind a job it leaves out for its own `if` (`always()`, not `failure()`) when a running job needs that job, so
  a downloader reached through one finds its artifact.
