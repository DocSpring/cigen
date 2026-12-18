### Skipping

- A step that runs a script git doesn't track is refused, so a change to that script can no longer leave the job
  skipping (#622). That covers a script outside the project or under `~` (`sh ../other/x.sh`), and a gitignored one
  that CI gets from a cache or the image (`sh tools/local.sh`, `./tools/local.sh`), whatever your own disk holds. A
  shell function's script counts where the function is called. A tool under `node_modules` still reads when an
  earlier step installs packages there (and its lockfile is hashed), and so does the file a needed job uploads
  as an artifact or the directory it uploads, downloaded anywhere but the root.
