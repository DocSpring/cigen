### Skipping

- Build output or a download to a path built from a value cigen can't see (`go build -o "$OUT/x"`,
  `cargo build --target-dir "$X"`, `curl -o "$X"`) makes the job always run, since it may land somewhere else on each
  run. A literal path under `$RUNNER_TEMP` is still read. Before, the job skipped (#616).
