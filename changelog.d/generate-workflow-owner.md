### Commands

- `cigen generate` refuses to overwrite a workflow or CircleCI config that another config generated into the same
  directory (code `generated_file_owned`), naming both configs. Before, two configs with a workflow of the same name
  silently overwrote each other's file, and the first config's jobs stopped running. `generate --check` refuses the same
  way. A file whose config was moved or renamed is still taken over.
