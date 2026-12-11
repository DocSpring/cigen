### Upgrading

- `vouch:` is removed: a step, job, workflow or top-level `vouch:` is now an `unknown_key` error that suggests
  `trust_inputs`. Replace each
  `vouch: "<reason>"` with `trust_inputs: "<reason>"`.
- `strict_inputs` defaults to `true`, so a step cigen can't read all of is now an error in `cigen generate` and
  `cigen validate` (code `refused_step`) where it used to make its job always run. A config with such a step fails to
  generate until each refused step gets `trust_inputs`, the job or project sets `strict_inputs: false`, or the job sets
  `always_run: true` (a job that runs every time anyway, with no `inputs` or with `always_run: true`, gets no error
  for a refused step). A step that fetches code or data at its latest version (a `git clone` of another repository, a
  task that pulls plugins, a download of "latest") has no honest reason to trust: set `always_run: true` on its job.

### Skipping

- A refused step never makes a job always run silently any more: it's an error under `strict_inputs`, or, with
  `strict_inputs: false`, set aside with a warning, and the job hashes its inputs and what cigen detects, so it can
  skip. A trusted step no longer refuses the steps after it for what cigen can't follow in it (a write it can't name, an
  environment file, git hooks), so a later `uses:` step, `- modules:` step, module end-of-job step or `$GITHUB_ENV`
  mention needs nothing. What cigen does follow in it (files written by name, links made) is carried as from any step,
  before the refused command and after it: a later step that runs a named download or a path through such a link is
  refused on its own, trusted, set aside or neither. That includes the refused command's own write
  (`curl -o a.sh && curl -o b.sh`), a download sent to a file by `>` or `tee` (`curl … > /opt/x.sh`), the file name a
  download takes from its URL (`curl -O`, `wget URL`), a cloud
  copy's `file://` or out-of-project destination, and each place a downloader cigen doesn't model may write
  (`fetchtool -qO ci/gen.sh URL`). A line cigen can't split into commands (`<<<`, `<(…)`, `|&`) is read a piece at a
  time between its `;`, `&&`, `||`, `|` and `&`.
  `cigen validate`'s help lists what a trusted step leaves unfollowed and says to declare in `inputs` what it then
  reads.
- Setting aside (`strict_inputs: false`) is for text cigen can't read. A step cigen reads and knows runs a file it
  never saw makes its job run every time even then, with `job_never_skips` and `cigen explain` naming the file: one an
  earlier step or the same one wrote (`apt-get -c` on a settings file it wrote included), a path through a symbolic
  link the job made, a script in a temporary directory, what a pipe hands a shell (`curl … | sh`), and a local action
  whose steps run a file an earlier step wrote. So does a download to, or an in-place edit of, a file outside the
  project (`curl -o ~/.npmrc …`, `curl … > ~/.npmrc`, `wget -qO- … | sudo tee /etc/apt/…`, `curl -o ../x.cfg`,
  `sed -i … /etc/…`, a downloader cigen doesn't model), since what it leaves can differ between runs with the same
  hash, even after a part of the step cigen can't read (a here-doc, an `eval`).
- A step refused only because an earlier step left something cigen can't follow (a write to a file it can't name, such
  as `cp a.json a-${{ job.check_run_id }}.json`, a script that writes `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV`, or
  git hooks it may have installed) is blamed on every earlier step that left it, in one error each, where
  `trust_inputs` goes (#595). Each error says cigen can't follow what the step leaves for later steps, quotes the write
  cigen couldn't name and names the later step. Trusting each step it names is enough: the trust isn't reported as
  unneeded.
- A local action whose steps run git after an earlier step may have installed git hooks is blamed on that earlier
  step too, as a `run:` step is.
- An artifact download cigen can't list (from another run, a third-party action, a name no needed job uploads) is such
  a writer too: a later step refused for it names the download step, which can take `trust_inputs`. When every writer
  named is trusted and the step is still refused, it holds its own error, so a trusted step never covers what another
  step left.
- A step in a `matrix:` job whose text differs per entry is one origin: one error, and one `trust_inputs` covers every
  entry.
- Steps are read in the order they run: a command's steps are read where the job calls it, so a command used last in
  the job is read last, and only steps after a write are refused for it (#595). Before, commands were read after all of
  the job's own steps, in name order. A command named elsewhere than as a step (inside a `when:`, in a parameter's
  value) is read both before and after every step.

### Commands

- `cigen generate` and `cigen validate` give an error (`refused_step`) for each step or job key cigen refuses under
  `strict_inputs` with no `trust_inputs`, located at the step (`commands.<name>.steps.<i>` for a command's step), with
  the line to paste and the hint for a spelling cigen reads. They warn about each step set aside (`step_set_aside`;
  `validate --strict` doesn't fail on it) and each `trust_inputs` that covers nothing (`trust_inputs_unneeded`). The
  `vouched_step` warning is gone.
- `cigen generate` prints ``note: job `<id>` runs every time: <reason>`` for each job that runs every time by design
  (no `inputs`, `always_run`, a need that always runs), so none does so without saying why. Each such note, and each
  "always runs" warning, prints once.
- A job that runs every time because a job it needs does names that job and why, in `cigen generate`'s note,
  `cigen validate`'s `job_never_skips` warning and `cigen plan`: for a need with a step cigen refuses (one that sets
  `always_run`), the step and where it is (#614). `validate` no longer warns a second time about a job that sets
  `always_run`.
- `cigen explain` lists "Trusted steps", "Steps set aside" and "Refused" in place of "Vouched steps", each with a
  `refused:` line per reason; its JSON has `derived.refusals` (`origin`, `why`, `handling`) in place of
  `derived.vouched`.
- `cigen replay`'s JSON has `trusted` in place of `vouched`, and `totals.trusted_steps` and `trusted_jobs` in place of
  `vouched_steps` and `vouched_jobs`, counting trusted and set-aside steps.

### Config

- `trust_inputs: "<reason>"` beside a `run:` or `uses:` step's own keys trusts a step cigen refuses, in a job or a
  command: a script the strict grammar can't read, a local action it can't place, a directory it can't place. Like an
  `unsafe` block in Rust, it skips cigen's checker for that step, and the config takes responsibility that the step's
  effects are covered by the job's inputs. The reason and the step are in the job's hash. It's an error on a step that
  calls a command, a cache step or a `- modules:` step.
- `strict_inputs: false`, at the top of the config, on a workflow or on a job (the most specific wins), sets refused
  steps aside with a warning rather than failing.
- A job's `trust_inputs:` mapping trusts a refusal from one of the job's own keys, such as a variable an `env:` sets for
  the whole job: `trust_inputs: { env.HOME: "<reason>" }`. It takes `env.<NAME>`, `defaults.run.working-directory` and
  `defaults.run.shell`, and covers that key only.
