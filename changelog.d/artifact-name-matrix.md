### Skipping

- An upload in a job with a cigen `matrix:` counts against its own name when that name uses no matrix value (Mastodon's
  `test-search` uploads `test-search-logs` on failure). Before, cigen read any upload from such a job as one that might
  take any name, so no job that extracted a same-run artifact could skip in that config.
