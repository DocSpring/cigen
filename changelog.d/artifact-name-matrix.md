### Skipping

- An upload in a job with a cigen `matrix:` counts against its own name when that name uses no matrix value (Mastodon's
  `test-search` uploads `test-search-logs` on failure). Before, cigen read any upload from such a job as one that might
  take any name, so no job that extracted a same-run artifact could skip in that config.
- Another job's upload named by a command's parameter (`name: << parameters.name >>`) may take any name, so a job that
  downloads a same-run artifact and extracts it is refused, as for any upload cigen can't name. Before, cigen read the name as that literal text, and the download skipped when
  the other job's upload of the same name changed.
