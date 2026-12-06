### Skipping

- Under `skip: planner`, a job whose `if` calls `always()` or `!cancelled()` (but not `failure()` or a bare
  `cancelled()`) and that downloads
  artifacts is now planned like any other job (#240). Its `if` is its own expression `&&` the plan, and the plan runs
  the jobs it downloads from whenever it runs, so its downloads find their artifacts. Before, the planner left it out
  and could skip the jobs it downloaded from.
- A job whose own `if` decides for itself (`always()`, `!cancelled()`, `failure()`) records no pass when a job it needs
  failed, was cancelled or skipped: it passed on a broken job's output, so the next run does its work again. The
  planner's gate records such a job only when every job it waits for, directly or not, passed in that run (a job that
  runs only on `failure()` or `cancelled()` may be skipped). In the job, such a job never records when another job
  whose `if` decides for itself is among the jobs it waits for.
- `GITHUB_ARTIFACT_FROM_SKIPPING_JOB` also warns about a `failure()` or bare `cancelled()` job that downloads from a job the planner plans,
  and about an `always()` or `!cancelled()` downloader the planner can't plan (no `inputs`), which makes the jobs it
  downloads from run on every commit.
