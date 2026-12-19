### Skipping

- A step refused because an earlier step ran a file that writes `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV` now names
  that file and how the earlier step reached it (`tools/setup.sh` → `tools/env.sh`, which names one), or where cigen
  lost the trail (a script run by a path it can't see).
