### Skipping

- A write outside the project whose result can differ between runs with the same hash makes the job always run (#564).
  That's a download into a file or folder outside it (`curl -o ~/.npmrc URL`, `wget -P /usr/local/bin URL`,
  `gh release download -D ~/.local/bin`, `git clone URL /opt/x`), an in-place edit of a file there (`sed -i … /etc/…`,
  `xxd -r`), text cigen can't see written into `/etc/hosts` (`echo "$ip db" | sudo tee -a /etc/hosts`), and a file
  `touch`, `mkdir`, `rm`, `chmod` or `chown` changes at a path built from a value cigen can't see (`touch "$OUT"`, a
  glob outside the project). So is an assignment before a program that may name where it writes, built from such a
  value (`DESTDIR=$X make install`, `PIP_TARGET=$X pip install x`): a name holding `DIR`, `PATH`, `ROOT`, `PREFIX`,
  `TARGET`, `DEST`, `HOME`, `BIN` or the like, or a value holding a `/`. These skipped before. A literal one does the
  same on every run, so it still skips. `$HOME`, `$RUNNER_TEMP`, `$RUNNER_TOOL_CACHE`, `$TMPDIR`, `$CARGO_HOME`,
  `$PWD` and `$(mktemp -d)` are values cigen sees, as is a variable the step's leading assignments set to one
  (`T=$RUNNER_TEMP/x; rm -rf "$T"`). In a container job, `/__w/_temp` (the runner's temporary directory there) counts
  as a temporary directory.
- A log, report or data file outside the project counts as a harmless write only directly in the home directory
  (`~/test.log`), as the docs say. One deeper or elsewhere (`/usr/local/share/x/list.txt`,
  `~/.local/lib/…/entry_points.txt`, which Python reads unnamed) makes the job always run.
- Text from a committed file written into `/etc/hosts` (`cat ci/hosts | sudo tee -a /etc/hosts`) leaves the job
  skipping only when every file is one the job's hash reads and nothing earlier in the job may have written into the
  project where cigen can't tell what: an action, a module's step, or a command it doesn't model (`aws s3 sync`,
  `gh run download -D ci`). Otherwise the job always runs.
- Any writer into `/etc/hosts` or apt's pin priorities passes the same check, not only a redirection or `tee`: a
  download (`curl -o /etc/hosts URL`, `aws s3 cp … /etc/hosts`), a remote copy, a link, a move, an in-place edit or a
  copy from outside the project makes the job always run. These skipped before. A `cp` or `install` of committed
  project files leaves it skipping, as `cat` of them does.
