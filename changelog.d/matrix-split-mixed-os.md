### Skipping

- Under `skip: planner`, cigen splits a job whose GitHub matrix runs on more than one OS into a job per entry, which
  the planner skips on its own. Each part has the check name GitHub gave its entry, and a job that needs the matrix job
  needs every part. A matrix the split would change for the workflow (`outputs`, a dependent reading its `needs`
  context, `max-parallel`) stays whole, and the `mixed_os_matrix` warning gives the reason.

### Upgrading

- Each split matrix job's parts run once after the upgrade, as their hashes are new. The parts lose `fail-fast`: a
  failing part no longer cancels the others.
- A runner group without `labels` (`runs-on: { group: big }`) now counts as an unknown OS, since it can hold Windows or
  self-hosted runners. The planner leaves such a job out, and under `cigen_install: job` a job on one with `inputs` is
  refused. Give the job `runner_platform`, or list the group's labels, to plan it.
