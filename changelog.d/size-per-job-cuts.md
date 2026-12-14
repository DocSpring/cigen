### GitHub Actions

- The plan job's outputs for each planned job are named by the job's place in the plan (`plan_0`, `hash_0`, `queued_0`
  and the rest) rather than by its id, so a long job id no longer costs bytes on every line that reads them. Error and
  warning text still names the job.
- On a GitHub runner, outside a container, a job gets each producer's outputs with one step that uses a local action,
  `.github/cigen/outputs-get`, in place of the four steps it carried before. A job in a container, or one whose
  checkout may move cigen's files, carries the steps inline as before.
- A simple `skip: planner` job takes about 2,850 bytes of the workflow, down from 2,920, and about 3,040 under a merge
  queue, down from 3,130.
