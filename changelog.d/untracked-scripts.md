### Skipping

- Under `skip: planner`, a job whose hash reads a file git doesn't track (an uncommitted script a self-hosted runner's
  workspace still holds) is left out of the plan, and hashes the file on its own runner (STATUS known problem 72). The
  planner hashed its own runner's copy, so a job on another runner whose copy changed could skip. The job's log says
  why it wasn't planned.
