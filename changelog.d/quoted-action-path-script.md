### Skipping

- A step whose program is a quoted script path is read instead of refused: `"./tools/x.sh"` in a job, and
  `"${{ github.action_path }}/x.sh"` or `"$GITHUB_ACTION_PATH/x.sh"` in a local composite action. An edit to the
  script still reruns the job.
