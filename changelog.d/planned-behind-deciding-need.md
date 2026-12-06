### Skipping

- Under `skip: planner`, a job behind a need whose `if` runs it after a failure (`always()`, `!cancelled()`) no longer
  runs when a job further back failed (#272). It ran, and the gate recorded its pass, so the next push with the same
  inputs skipped it. The workflow now gets a `cigen_behind_<need>` job for each such need. It waits for every job behind
  the need, runs only when one of them failed or was cancelled, and fails, so the job after the need skips, as GitHub's
  implicit `success()` would make it. On a green run it's skipped and takes no runner, and a failed planner still runs
  every job.
