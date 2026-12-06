### Skipping

- Under `skip: planner`, a job behind a need whose `if` runs it after a failure (`always()`, `!cancelled()`) no longer
  runs when a job further back failed (#272). It ran, and the gate recorded its pass, so the next push with the same
  inputs skipped it. It now needs every job behind such a need and skips when any of its needs failed or was
  cancelled, as GitHub's implicit `success()` does. That takes two clauses in its `if`, however many jobs are behind
  the need. When the planner itself fails, such a job skips too; the gate fails that run anyway.
