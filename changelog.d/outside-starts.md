### Skipping

- With `strict_inputs: false`, a download into the step's directory makes the job always run after a `cd` to the home
  directory or to an absolute path that isn't a temporary directory (`cd ~`, a bare `cd`, `cd /etc`). So does one in a
  `working-directory` or `defaults.run.working-directory` outside the project (`..`, `${{ runner.workspace }}`), and
  one sent there with `>` or `tee` after `cd ..`. Before, the step was set aside and the job could skip after what the
  URL served changed (#746).
