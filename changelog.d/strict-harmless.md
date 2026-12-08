### Skipping

- Steps that run nothing from the checkout no longer make a job always run: a backslash in double quotes
  (`printf "a\tb\n"`), a brace group of literal words (`--exclude={"*.br","*.gz"}`), a quoted pattern as an option's
  value (`tar --exclude='*.br'`, `find -name '*.rb'`), a glob among `tar`'s files (`public/packs*`), and a write to
  `/etc/hosts`, apt's pins, or apt's settings, sources and mirror list or dockerd's `daemon.json` when cigen reads all
  of what's written (`printf '…' | sudo tee /etc/apt/apt-mirrors.txt`) and every setting and line in it is one that
  runs nothing. Any other write outside the project, however its path is spelled (`/etc/apt/./apt.conf`,
  `/etc//apt/…`), a copy included, makes the job always run even as a step's last command, except a log or report in
  `/tmp`, `$RUNNER_TEMP` or directly in the home directory; a later step that runs such a log or points a program at it
  makes the job always run too. A file written into a folder of the home directory or under a non-log name in `/tmp`
  (`echo x > ~/ws/target` before `persist_to_workspace`) now makes the job always run: write it in the project, or as a
  log or report (`~/target.txt`, `/tmp/ws/target.txt`).
- A script a step names with a backslash or a space in its quoted name (`sh "tools\run.sh"`, `sh "tools/a b.sh"`)
  is hashed under the name bash uses, and so is one with a space written as `$'…'` or `\ ` (#450).
- Every warning that a step makes its job always run now names a spelling cigen reads instead, most often a script
  file the step runs by name (`bash ci/step.sh`).
