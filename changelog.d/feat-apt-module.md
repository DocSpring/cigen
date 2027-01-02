### Config

- The `apt` module installs Linux system packages: `modules: [{ apt: { packages: [libssl-dev, xvfb] } }]`. It caches
  the `.deb` files apt downloads, as the `playwright` module does, and installs nothing off Linux, so a matrix with
  macOS or Windows entries needs no `if:`. The package list, with any pinned `name=version`, goes into the job's hash.
  A package the mirror moves to a new version doesn't rerun the job, so pin the version when the result depends on it
  (#1085).
