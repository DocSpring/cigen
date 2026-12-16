### Skipping

- A Docker action from another repository has its image looked up by digest, so the job reruns when the image's tag
  moves, even when the action is pinned by commit. cigen reads the action's `action.yml` and Dockerfile at that commit.
  If cigen can't fetch them, the job runs every time.
