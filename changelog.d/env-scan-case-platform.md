### Skipping

- A job that runs only on GitHub-hosted Linux runners or CircleCI's cloud Linux executors no longer follows a file name
  in another letter case when it searches for writes to `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV`. On those
  runners `sh tools/B.sh` can't run `tools/b.sh`. A word in a docstring (`changes`) no longer reaches a file such as
  `CHANGES` and refuses the job. Jobs on macOS, Windows, self-hosted runners or a runner cigen can't place still follow
  every case match.
