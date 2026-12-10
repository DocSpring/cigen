### Skipping

- A write outside the project whose result can differ between runs with the same hash makes the job always run
  (#564): a download to, or `sed -i` of, a file outside it (`curl -o ~/.npmrc URL`, `sed -i … /etc/…`), and a file
  `touch`, `mkdir`, `rm`, `chmod` or `chown` changes at a path built from a value cigen can't see (`touch "$OUT"`, a
  glob outside the project, `DESTDIR=$X make install`). These skipped before. A literal one does the same on every
  run, so it still skips. In a container job, `/__w/_temp` (the runner's temporary directory there) counts as a
  temporary directory.
