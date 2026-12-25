### Upgrading

- Jobs that read files with a `filter` attribute (Git LFS files among them) rerun once after the upgrade, as their
  hashes are new.

### Skipping

- A filter driver's commands now count by the repository files they run, not only by their config (STATUS known
  problem 54). When a `smudge` command runs `sh tools/smudge.sh`, editing that script, or a tracked file it names,
  reruns the jobs that read the files the filter covers. Git LFS's `lfs.fetchinclude`, `lfs.fetchexclude` and
  `.lfsconfig` count too. cigen reads a driver's commands only when each line is plain words. Anything else, or a path
  git doesn't track, makes those jobs run every time.
