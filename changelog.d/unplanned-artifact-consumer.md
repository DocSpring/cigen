### Skipping

- Under `skip: planner`, a job whose `if` calls `always()` or `cancelled()` (but not `failure()`) and that downloads
  artifacts is now planned like any other job (#240). Its `if` is its own expression `&&` the plan, and the plan runs
  the jobs it downloads from whenever it runs, so its downloads find their artifacts. Before, the planner left it out
  and could skip the jobs it downloaded from.
- A job whose own `if` decides for itself (`always()`, `!cancelled()`, `failure()`) records no pass when a job it needs
  failed, was cancelled or skipped: it passed on a broken job's output, so the next run does its work again. The
  planner's gate records such a job only when everything it needs passed or skipped.
- `GITHUB_ARTIFACT_FROM_SKIPPING_JOB` also warns about a `failure()` job that downloads from a job the planner plans,
  and about an `always()` or `!cancelled()` downloader the planner can't plan (no `inputs`), which makes the jobs it
  downloads from run on every commit.
