### Config

- The node module accepts `.nvmrc` and `.node-version` side by side when they name the same Node (a leading `v`
  aside), and hashes both, so a change to either reruns the job. Two that disagree fail with a message naming the
  file to change. Before, any two were refused.
