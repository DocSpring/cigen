### Skipping

- `cigen_gate` fails when a job was skipped for no reason a skip may have, naming the job. Before, it took any skip as
  fine, so a job that a generated condition skipped by mistake left the gate green while it never ran. A job may skip
  when the plan skipped it, when its own `if` may be false (an `if` of status functions only, such as `always()` or
  `success() || failure()`, can't be), or when a job it needs skipped for such an `if` in the same run, unless its own
  `if` runs it past a skipped need (`always()`, `!cancelled()`, `!failure()`). A job whose `if` GitHub reads as written
  (a test report's `success() || failure()`, or a job with no planned job before it) may also skip after any job up its
  chain that skipped, as GitHub's `success()` reads them all, a job the plan skipped included. In a planned workflow, an
  `if` that hides a status function inside a comparison (`failure() == false`) is a config error; a skip behind a failed
  job fails the gate through the failure. The gate now needs `cigen_plan` too, to read the plans, and puts cigen on its
  runner for the new `cigen gate-check`, with or without a pass store: from the install job's artifact, or the release.
  If cigen can't be installed, the gate fails and says so, even when the runner already has another cigen on its `PATH`.
  The planner failing still never fails the gate, and explains the skip of a job after a planned one whose `if` reads
  it through GitHub's own `failure()` or `success()` (`!failure()`).
- A job that calls a reusable workflow, in a planned workflow with a `cigen_install` job, runs again when it follows a
  planned job. Its condition read the install job's result, which wasn't among its needs (it runs no steps, so it takes
  no cigen), and so it never ran, while the gate passed. It no longer counts the install job as a need.
