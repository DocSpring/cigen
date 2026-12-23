### Skipping

- The environment-file search now fails closed where a file reaches more files by a route cigen can't name (#570).
  The step then counts as one that may write `$GITHUB_ENV`, so the job's later steps always run. This covers a
  makefile's `include` by a pattern or a variable and a `Rakefile`'s `Dir[...]` load. It also covers just's `mod` and a
  run across workspaces (`turbo`, `nx` and `lerna`). A script line that names the script's own path (`$0`,
  `BASH_SOURCE`) counts unless it only prints a message. A script that sources a file by a path cigen can't see
  (`. "${D}/env"`, ``. "`pwd`/env"``) counts too.
- The search matches `GITHUB_ENV`, `GITHUB_PATH` and `BASH_ENV` in any letter case. A file name in another case
  leads to each project file it may open on a runner whose file system ignores case. A quoted name that holds a
  space (`sh "tools/my setup.sh"`) is followed too.
