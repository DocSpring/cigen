# `go` module

Installs Go at the version your project pins, downloads its modules, and caches the module and build caches. GitHub
Actions only, for now.

```yaml
jobs:
  test:
    image: ubuntu-latest
    modules:
      - go
    inputs: ['**/*.go']
    steps:
      - run: go test ./...
```

## Parameters

| Parameter | Default                                                                                                                                  | Meaning                                                               |
| --------- | ---------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| `version` | what `.go-version` in `path` or the nearest folder above it says, else the `toolchain` line of `go.work` or `go.mod`, else its `go` line | a Go release (`1.23.4`) or a line (`1.23`, `1.23.x`)                  |
| `install` | `true`                                                                                                                                   | download the modules (`go mod download`)                              |
| `cache`   | `true`                                                                                                                                   | cache the module cache (`GOMODCACHE`) and the build cache (`GOCACHE`) |
| `path`    | `.`                                                                                                                                      | the directory holding `go.mod`                                        |

- The version comes from `version:`, else `.go-version` (its first line that isn't a comment) in `path` or the nearest
  folder above it, else the manifest the go command reads: `go.work` when there's one in `path` or a folder above it
  (workspace mode), else `go.mod`. In the manifest the `toolchain` line wins over the `go` line, as
  `actions/setup-go` reads them. `.go-version` wins over the manifest because it names the Go to build with, while the
  `go` line names the oldest Go that may build the module.
- setup-go sets `GOTOOLCHAIN=local`, so the go command builds with the Go it installed and never downloads another. A
  version older than the manifest's `go` line would fail every build, so it's an error when cigen loads the job.
- A line (`go 1.23`, `1.23`, `1.23.x`) floats: the job's hash covers the newest stable release it takes in, from Go's
  release list (`https://go.dev/dl/?mode=json&include=all`), and the job installs that release. When Go 1.23.5 ships,
  a job on `1.23` reruns, and installs 1.23.5. A release (`go 1.23.4`, `toolchain go1.23.4`) doesn't float.
  Prereleases (`go 1.24rc1`) are refused for now.
- `go.work`'s `use` directives and the local targets of `replace` directives (`replace x => ../lib`) name folders the go
  command reads: their `go.mod` and `go.sum` are inputs. A folder outside the repository is an error.

## What it adds to a job

1. `actions/setup-go`, pinned to a commit, installing the release the hash step resolved the version to, with
   setup-go's own cache off. Without a hash step, or when the version couldn't be resolved (the hash is then used once,
   so the job runs), it gets the version as written, or the file it came from, which setup-go reads itself, with
   `check-latest`.
2. With the cache, a step that points `GOMODCACHE` and `GOCACHE` at a folder in the runner's temporary directory, and
   `actions/cache/restore` of it, keyed by the OS, the architecture, the Go that runs and the `go.sum` files (`path`'s,
   and in workspace mode `go.work.sum` and each workspace module's), falling back to the newest cache for the same Go.
3. With `install`, `go mod download`, after `cd <path> &&` when `path` isn't `.`.
4. With the cache, after the job's own steps, `actions/cache/save`, when the restore missed and the steps passed, and
   only under a trigger that runs its own ref's code (`push`, `pull_request`, `merge_group`, `workflow_dispatch`,
   `schedule`). The build cache only fills while the job's steps build and test, so the save waits for them; the
   `python` module saves right after its install instead. setup-go's own cache saves under other triggers too, so the
   module doesn't use it.

## Inputs

The module adds `go.mod` and `go.sum` in `path`; `go.work`, `go.work.sum` and `.go-version` in `path` and in each folder
above it; and the `go.mod` and `go.sum` of each module `go.work` uses and each local `replace` target. Its resolved
parameters, its steps and the Go release its version resolves to go into the job's hash.

Not covered: the code of other modules in the repository (a workspace module's or a `replace` target's `.go` files;
only their `go.mod` and `go.sum` are inputs), `vendor/`, and Go settings outside the repository (`go env -w`, `GOFLAGS`
and other variables the job sets in its `env:` are in its hash). Declare those in the job's `inputs`.
`cigen replay` hashes the Go version by name, without resolving it: Go's release list has no release dates.
