### Skipping

- The strict reader reads three common steps that made a job always run (#613): a checksum check of downloaded files
  after `echo` (`echo "<sum>  $RUNNER_TEMP/tool.tgz" | sha256sum -c`, every file under `$RUNNER_TEMP` or `/tmp`), a
  lookup through `command` (`command -v tmux || …`), and `$RUNNER_TEMP` at the start of an argument to a script the
  project holds, with no glob (`scripts/collect "$RUNNER_TEMP/out"`). A checklist from a file, or naming a file in
  the project or under `$HOME` (where GitHub-hosted runners check out), `sha256sum` without `-c` before `sh`,
  `command ls`, a script named by a variable and `docker run -v "$PWD/…"` still make the job always run.
