### Config

- A `go` module (GitHub Actions; #448) installs Go at the version the project pins (`.go-version`, else the
  `toolchain` line, else the `go` line, of `go.work` or `go.mod`) with `actions/setup-go`, runs `go mod download`, and
  caches `GOMODCACHE` and `GOCACHE`, saved after the job's steps only under a trigger that runs its own ref's code. A
  Go line (`go 1.23`) is hashed as the newest release it takes in, from `go.dev/dl`, so a new release reruns the job.
  `go.mod`, `go.sum`, `go.work`, `go.work.sum` and those of the workspace's modules and local `replace` targets are
  inputs, read as the go command reads them (`replace(` without a space included), through tracked symbolic links,
  with `vendor/modules.txt` and the workspace file `GOWORK: ${{ github.workspace }}/<path>` names. A job with
  `toolchains: [go]` hashes no other toolchain's lockfiles. `go test` results in the restored build cache are expired
  (`go clean -testcache`), so a test depending on what Go's test cache doesn't track runs again; `test_cache: true`
  replays them.
