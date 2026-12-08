### Skipping

- Steps that run nothing from the checkout no longer make a job always run: a backslash in double quotes
  (`printf "a\tb\n"`), a brace group of literal words (`--exclude={"*.br","*.gz"}`), a quoted pattern as an option's
  value (`tar --exclude='*.br'`, `find -name '*.rb'`), a glob among `tar`'s files (`public/packs*`), and a write to
  `/etc/hosts`, apt's pins, or apt's settings, sources and mirror list or dockerd's `daemon.json` when cigen reads all
  of what's written (`printf '…' | sudo tee /etc/apt/apt-mirrors.txt`) and every setting and line in it is one that runs
  nothing. Any other write outside the project, however its path is spelled (`/etc/apt/./apt.conf`, `/etc//apt/…`,
  `../../../etc/apt/…`), a copy included, makes the job always run even as a step's last command, except anything but a
  dotfile in or under `/tmp` or `$RUNNER_TEMP` and a log or report directly in the home directory; a later step that
  runs such a file or points a program at it makes the job always run too, and so does a path through a committed
  symbolic link that leads out of the project. A copy's directory counts written in an option too
  (`cp --target-directory=/tmp/d`, `tar -C/tmp/u`). An extraction that keeps its members' absolute or `..` paths
  (`tar -P`, `--absolute-names`, `bsdtar -P`, `unzip -:`, `7z -spf`) and a script run from a temporary directory
  (`sh /tmp/d/x.sh`) make the job always run, and so does any word naming a path under a temporary directory an
  `actions/cache` or `actions/download-artifact` step restored into (`nohup /tmp/d/x`). Only an option that names a
  directory counts as a copy's target, so `rsync --exclude=/node_modules` and `tar -C./build` keep a job skipping. A
  file written into a folder of the home directory now makes the job always run. On CircleCI that includes a
  `persist_to_workspace` root in the home directory (`echo x > ~/ws/target`): use a root under `/tmp` (`root: /tmp/ws`),
  which keeps the job skipping.
- A script a step names with a backslash or a space in its quoted name (`sh "tools\run.sh"`, `sh "tools/a b.sh"`)
  is hashed under the name bash uses, and so is one with a space written as `$'…'` or `\ ` (#450).
- Every warning that a step makes its job always run now names a spelling cigen reads instead, most often a script
  file the step runs by name (`bash ci/step.sh`).
