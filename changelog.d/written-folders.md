### Skipping

- A folder a download or copy filled under a temporary directory counts as what it wrote (#621). After
  `curl -o "$RUNNER_TEMP/dl/x.sh" …`, a later step's `tools/check.sh "$RUNNER_TEMP/dl"` (or `/tmp/dl`, or a path under
  it, the temporary directory itself, a spelling with `//` or `.` parts, `-I/tmp/dl`, or a local composite action's
  `run:` naming it) let the script run the download while the job skipped. The job now always runs.
- The same holds for a download into the project (#635): after `curl -o dl/x.sh …`, a later word naming `dl`
  (`./dl/`, `"$GITHUB_WORKSPACE/dl"`) or the project's root (`.`) makes the job always run. Folders are compared
  ignoring case and with `/private/tmp` read as `/tmp`, as on a macOS runner; a `..` under the temporary directory
  counts; and `${{ runner.temp }}` or `${{ github.workspace }}` in a local composite action's `run:` names the
  directory.
