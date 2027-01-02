# `deno` module

Installs Deno at the version the project pins, with `denoland/setup-deno`, and caches `DENO_DIR`, the modules and
packages Deno downloads. It works on GitHub Actions, on Linux, macOS and Windows runners.

```yaml
jobs:
  check:
    image: ubuntu-latest
    modules: [deno]
    inputs: ['src/**']
    steps:
      - run: deno task check
```

## Parameters

| Parameter | Default                                                                                                     | Meaning                                                                                                                                                           |
| --------- | ----------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `version` | what `.dvmrc` in `path` or the nearest folder above it says, else the `deno` line of `.tool-versions` there | a Deno release (`2.1.4`) or a line (`2`, `2.x`, `2.1`, `2.1.x`), maybe with a leading `v`                                                                         |
| `cache`   | `true`                                                                                                      | cache `DENO_DIR`, the modules and packages Deno downloads, keyed by `deno.lock` (else `deno.json` or `deno.jsonc`) in `path`; with none of them, there's no cache |
| `path`    | `.`                                                                                                         | the directory holding `deno.json` or `deno.lock`                                                                                                                  |

- The version comes from `version:`, else the nearest pin in `path` or a folder above it. In each folder `.dvmrc`
  comes first, then the `deno` line of `.tool-versions`. With no pin, generation fails: the module doesn't pick a Deno
  for the project.
- `deno.json`'s own `version` field is the package's version, not Deno's, so the module doesn't read it.
- A `.dvmrc` holds one version and nothing else. A `deno` line in `.tool-versions` names one version, with no fallback
  versions or comment after it. setup-deno reads both files that way.
- A channel (`canary`, `rc`, `lts`, `latest`), a commit and a range with operators (`^2.1`, `>=2`) are refused: each
  moves without any file changing, so cigen couldn't hash what the job runs. So are `2.X` and `2.*`: write `2.x`.
- Don't add your own `setup-deno` step beside it.

## What goes into the job's hash

The Deno release the pin resolves to. An exact pin (`2.1.4`) resolves to itself. A line resolves to the newest stable
release it takes in, from Deno's release list (`https://dl.deno.land/versions.json`), the list setup-deno installs
from: `2` and `2.x` take in every stable 2.y.z, and `2.1` every 2.1.z. Prereleases (`2.0.0-rc.1`) never match. So a
new Deno release that a line takes in reruns the job, and the job installs the release its hash names.

If the list can't be fetched, or lists no stable release the line takes in, the hash gets a value used only once, so
the job runs. An older release is never taken instead.

The pin's file (`.dvmrc` or `.tool-versions`, in `path` and every folder above it) and `deno.lock`, `deno.json` and
`deno.jsonc` in `path` are inputs too, so changing any of them reruns the job.

## Limits

- GitHub Actions only. On CircleCI, generation fails.
- The cache key reads `deno.lock`, `deno.json` and `deno.jsonc` in `path` only. A workspace member whose lockfile is at
  the workspace root gets its key from its own `deno.json`: set `path` to the root to key on the lockfile.
- A cache never makes a job skip. A cold or broken cache only makes it slower.

## Steps

1. `denoland/setup-deno`, with `deno-version` set to the release the hash step resolved the pin to, else the pin as
   written, and its own cache off.
2. With `cache` and a key file:
   1. A step that sets `DENO_DIR` to a folder under the runner's temporary directory.
   2. `actions/cache/restore` of that folder, under a key naming the OS, the architecture, the Deno that runs and the
      key files. It falls back to the newest cache for the same Deno.
   3. After the job's own steps, `actions/cache/save` of the folder, only when the restore missed, the steps passed,
      and the run is a `push`, `pull_request`, `merge_group`, `workflow_dispatch` or `schedule` run: a trigger that
      runs its own ref's code, never `pull_request_target`.
