### Skipping

- A makefile that runs a value make takes from a command or a file (`TOOL := $(shell cat .tool)`, `$(file <.tool)`,
  `TOOL != cat .tool`) now makes the job's later steps run. Before, a program named that way could write
  `$GITHUB_PATH` and the job still skipped (#992).
