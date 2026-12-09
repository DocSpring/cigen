### Skipping

- A step that runs a script writing `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV` (`sh tools/setup_path.sh`, adding the
  project's `bin` to `PATH`) now makes the job always run when a later step runs a command (#523). Before, a later
  `make` could run the project's `bin/make` while the job skipped. cigen counts any file a step names that mentions one
  of the three, since it doesn't read the script.
