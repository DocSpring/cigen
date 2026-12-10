### Config

- The ruby module accepts `.ruby-version` and `.tool-versions` side by side when they name the same Ruby (a `ruby-`
  prefix aside), and hashes both, so a change to either reruns the job (#593). Two that disagree fail with a message
  naming both files and versions and the `ruby` line to change. Before, any two were refused.
- The ruby module accepts `version:` beside `.ruby-version` and `.tool-versions` when they all name the same Ruby (a
  `ruby-` prefix aside, nothing looser: `4.0` doesn't match `4.0.10`), and hashes every file. A mismatch fails naming
  `version:`'s value and each file's. Before, `version:` with any version file was refused.
