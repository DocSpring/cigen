### Skipping

- Steps that run nothing from the checkout no longer make a job always run: a backslash in double quotes
  (`printf "a\tb\n"`), a brace group of literal words (`--exclude={"*.br","*.gz"}`), a quoted pattern as an option's
  value (`tar --exclude='*.br'`, `find -name '*.rb'`), a glob among `tar`'s files (`public/packs*`), and a write to
  `/etc/hosts`, apt's pins, or apt's settings, sources and mirror list or dockerd's `daemon.json` when cigen reads all
  of what's written (`printf '…' | sudo tee /etc/apt/apt-mirrors.txt`) and every setting and line in it is one that
  runs nothing.
- Every warning that a step makes its job always run now names a spelling cigen reads instead, most often a script
  file the step runs by name (`bash ci/step.sh`).
