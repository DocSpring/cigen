### Skipping

- A step that runs a script writing `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV` (`sh tools/setup_path.sh`, adding the
  project's `bin` to `PATH`) now makes the job always run when a later step runs a command (#523). Before, a later
  `make` could run the project's `bin/make` while the job skipped. cigen doesn't read the script: it searches each file
  a step names for the three names, so a name the script builds, a script it runs, a task runner's file and a local
  action's steps still get past it (#529). `cigen validate` gives this reason's own advice.
