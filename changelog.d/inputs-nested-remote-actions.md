### Skipping

- The actions a composite action from another repository uses in turn are resolved to their commits, so the job
  reruns when a nested tag moves. Before, only the outer action's commit was hashed. The plan hands the nested commits
  to each job, and the job checks them again when it starts. A nested `./path`, which the runner reads from the
  calling workflow's workspace, makes the job run every time.
