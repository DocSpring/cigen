### Skipping

- A file reached through a task runner's files (a `Rakefile`, `lib/tasks/*.rake`, a `package.json`, and what they name)
  counts as writing `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` only when its text does. Before, a script there run by a
  computed path (`sh ${dir}x.sh`) made every `rake` step, and every step after one, unhashable: on Discourse, every job.
