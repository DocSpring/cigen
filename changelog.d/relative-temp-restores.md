### Skipping

- A cache or an artifact restored into the runner's temporary directory through a path relative to the workspace
  (`path: ../../_temp/d`, or `${{ github.workspace }}/../../_temp/d`) now counts as a restore into temp. Before, a later
  step that read from it could leave the job skipping when the restored files changed
  ([#474](https://github.com/DocSpring/cigen/issues/474)). After such a restore, a word whose `..` climbs above its
  step's directory (`cat ../../_temp/d/x`), or above a variable, makes cigen refuse the step as well.
