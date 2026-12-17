### Skipping

- A step that runs a script CI's checkout doesn't have is refused, so a change to that script can no longer leave the
  job skipping (#622). That covers a shell's script outside the project or under `~` (`sh ../other/x.sh`), a gitignored
  one (`sh tools/local.sh`), and a path run as the command word that climbs out of the project. A shell function's
  script counts where the function is called.
