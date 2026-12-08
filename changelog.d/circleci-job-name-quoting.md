### CircleCI

- A job whose id holds a space or another character the shell reads (`x y`, from `jobs/x y.yml`, which runs as
  `x_y`) skips again. Its id wasn't quoted in the setup job's `cigen plan --job` or in `cigen hash --job`, so they
  failed with "unexpected argument": the plan fell back to running every job, and the job's pass was never recorded.
