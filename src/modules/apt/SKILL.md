---
name: apt
description: Install Linux system packages in a cigen job with the apt module, `modules: [{ apt: { packages: [...] } }]`. Use when a cigen job needs `apt-get install`, instead of writing the install step by hand.
---

# The `apt` module

List the packages the job needs:

```yaml
jobs:
  build:
    modules:
      - apt:
          packages: [libwebkit2gtk-4.1-dev, xvfb]
    inputs: ['src/**']
    steps:
      - run: cargo build
```

- Replace the job's own `apt-get update` and `apt-get install` steps with it, and drop their `if: runner.os == 'Linux'`:
  the module installs nothing off Linux.
- Use Debian package names, each with an optional `=<version>`. Nothing else is accepted.
- Pin `name=version` when the job's result depends on the exact version: a package the mirror moves to a new version
  doesn't rerun the job, and a pinned one does.
- Leave `deb_cache` on. It caches the `.deb` files so a slow mirror doesn't stall the job.
- A cache never makes a job skip. A cold or broken cache only makes it slower.
