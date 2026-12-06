### Skipping

- A matrix runner written `${{ matrix.OS }}` or `${{ matrix['os'] }}`, or whose value is a list of labels, is resolved
  per entry too, as GitHub resolves it. A runner group named by an expression with no `labels:`
  (`group: ${{ vars.GROUP }}`) used to count as Linux: replay counted its runs as skipping and, with
  `cigen_install: { job }`, the job took the Linux build. It now counts as a runner cigen can't resolve, so with
  `inputs` under an install job it's a generate error. A matrix `exclude` or `include` now matches as GitHub's does,
  leaf by leaf and ignoring case, so replay no longer counts entries GitHub leaves out; an include that matches adds
  only its keys that aren't the matrix's own dimensions, and a key it adds in another case replaces the earlier one.
