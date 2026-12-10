### Skipping

- The strict reader reads four common steps that made a job always run (#613): a checksum check after a pipe
  (`echo "<sum>  $RUNNER_TEMP/tool.tgz" | sha256sum -c`), a lookup through `command` (`command -v tmux || …`),
  `$RUNNER_TEMP` or `$HOME` at the start of an argument to a script the project holds
  (`scripts/collect "$RUNNER_TEMP/out"`), and `$PWD` at the start of a `docker run -v` source. `sha256sum` without
  `-c` before `sh`, `command ls`, a script named by a variable and `docker run -w` still make the job always run.
