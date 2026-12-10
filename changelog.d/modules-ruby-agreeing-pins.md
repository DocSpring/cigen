### Config

- The ruby module accepts `.ruby-version` and `.tool-versions` side by side when they name the same Ruby (a `ruby-`
  prefix aside), and hashes both, so a change to either reruns the job (#593). Two that disagree fail with a message
  naming both files and versions and the `ruby` line to change. Before, any two were refused. A version file and
  `version:` together are still an error, as in the node module.
