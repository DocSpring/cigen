### Config

- `cigen validate` refuses a job's `github: { needs }` that names a job cigen adds (`cigen_gate_<workflow>`,
  `cigen_plan`, `cigen_install`) (#578). The block is passed through, and the gate needs every job, so `generate` wrote
  a cycle and GitHub refused the whole workflow file. The error names the job and says to require the gate in branch
  protection instead.
