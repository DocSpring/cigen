### Skipping

- GitHub's old workflow commands make the job always run in any letter case and with parameters
  (`::set-env name=PATH::…`, `::ADD-PATH::`), not only as `::set-env::` and `::add-path::` (#532). So does
  `ACTIONS_ALLOW_UNSECURE_COMMANDS` set to anything but `false` in an `env:` or written to `$GITHUB_ENV`: any step may
  then print a command cigen can't see, such as one a `printf` builds.
