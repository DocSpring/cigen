### Skipping

- cigen keeps its runner state out of the checkout on GitHub Actions, so a step that walks the checkout (a formatter, an
  untracked-files check, `git status --ignored`) never sees it: pass markers go under `~/.cache/cigen/skip-cache/<job>`,
  and the file-hash cache and the cigen an install job builds under `$RUNNER_TEMP/cigen/`. **After upgrading, every
  job with `inputs` runs once:** the cache path is part of actions/cache's version, so pass markers saved by an older
  cigen no longer match. That's the safe direction.
- `cigen hash --cache` keys each file by its absolute path, so a cache file two checkouts share never gives one
  checkout's digest to a file of the other with the same path, size and mtime.
- A home cigen can't write (a container that runs as a user who doesn't own `/github/home`) warns and records nothing,
  so the job stays green and runs again next time, where the record step used to fail the job.
- With `cigen_install: { job }`, jobs run `.github/cigen/prepare.sh` to put the downloaded cigen on `PATH`, a shared
  file like `install.sh`, which `cigen generate` writes too.
