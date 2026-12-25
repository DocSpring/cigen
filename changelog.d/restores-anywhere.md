### Skipping

- A cache or an artifact restored outside the project, anywhere and not only in a temporary directory (`~/.cache/d`,
  `/opt/d`), is now checked: a later word naming a path under it makes the job always run. After a step cigen doesn't
  model, a command that names a path outside the project makes the job always run too, unless it's a utility that
  never runs its operands (`mkdir`, `cp`, `cat`, `tar` and the like). Such a step is a third-party cache
  such as `Swatinem/rust-cache`, a fork of `actions/cache`, a local action that isn't composite, a restore whose
  `path:` cigen can't place, or on CircleCI a `restore_cache` or an orb's command. Programs on `PATH` and scripts in
  the project still skip.
