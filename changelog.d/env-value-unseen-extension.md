### Skipping

- An `env:` value that names a file whose extension cigen can't see (`SCRIPT: tools/a.${{ vars.EXT }}`, `deploy.$EXT`)
  counts as naming a script, so the step is refused, in a job and in a local composite action. Before, an edit to
  `tools/a.sh` left the hash as it was.
