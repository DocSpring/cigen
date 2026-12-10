### Skipping

- A folder a download or copy filled under a temporary directory counts as what it wrote (#621). After
  `curl -o "$RUNNER_TEMP/dl/x.sh" …`, a later step's `tools/check.sh "$RUNNER_TEMP/dl"` (or `/tmp/dl`, or a path under
  it) let the script run the download while the job skipped. The job now always runs.
