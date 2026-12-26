# Contributing a `cigen analyze` rule

A rule is one YAML file, `analyze/rules/<id>.yml`, and its fixtures, `analyze/rules/<id>/`. cigen embeds every rule at
build time, so a new rule needs no Rust. The user docs are `docs/src/content/docs/analyze.md`.

## The rule file

Unknown keys are errors. Fields:

- `id`: kebab-case, the file's name. An id is permanent: findings, baselines and agents name it. A rule that's replaced
  keeps its file with `status: retired`, and the new rule lists the old id in `aliases`.
- `version`: bump it when the rule's logic changes what it finds, so baselines report its findings as new once. Prose
  changes don't need a bump.
- `title`, `why` (folded, `>`), `references` (links to the vendor's docs).
- `credit` (optional): who the rule's idea came from, when it came from someone outside cigen, as a list of `name`,
  `url` (`https://`, the post or page where they made the point) and an optional `note`. A rule cigen thought of
  leaves `credit` out; never set it to cigen. Credit only the person a rule was built from, not everyone who has
  recommended the same practice. Findings carry it in the JSON report beside `references`.
- `category` (`speed`, `cost`, `cache`, `reliability` or `hygiene`), `providers` (`[github]`), `cigen` (`generates`
  when cigen's generated CI does it out of the box, else `recommends`).
- `impact`, `confidence`: `low`, `medium` or `high`. `high` confidence means an agent may apply the edits without
  judgment: they fix exactly what was found, every time. A guess (a timeout's length, whether a script reads history)
  is `low`. A rule is `high` only when at least 20 of its findings on real repositories, read by hand, are at least 90%
  right, and the pull request records them (the repository, the finding, right or wrong and why). A finding with no
  edits reports `low` whatever its rule says.
- `assurance`: `lower` when the fix runs fewer checks (skipping, narrower triggers, `fail-fast`); a person decides
  those, and `--fix-safe` never applies them. A fix must never be able to cause a false skip: point skip-related
  findings at cigen's last-pass skipping, never at a narrower `paths:` filter.
- `detection`: `static` (files only). `history` and `online` rules are listed in `skipped_rules` until cigen reads git
  history and the CI's API.
- `scope`: `workflow`, `job` or `step`, the place a finding is about.
- `when` and `fires`: CEL. `when` picks the places the rule applies to; `fires` is true where the practice is missing.
- `evidence`: `at`, a path from the scope's node to the line to show, and `text`, what was found in the rule's own
  words. The finding names the file, line, job, step and action in data fields beside it.
- `fix.edits`: `set` (with `value`, and `before: <sibling key>` to place it), `remove` and `pin`, each with a `path`
  from the scope's node and an optional CEL `when`. `fix.prompt`: what an agent does when it can't apply the edits.

A rule has no `verify`: every finding's is `cigen analyze --finding <id>`, which the engine writes.

`title`, `why`, `evidence.text` and `fix.prompt` are fixed words, and a `%{` in them is an error when the rules load: a
template there would copy the repository's text (a job id, a file name) into words an agent reads as instructions, so
a crafted name could tell it what to do. Templates (`%{expr}`, not `${{ }}`, so GitHub expressions in values stay
literal) are allowed in edit values only.

## Facts

Every scalar is a string (an absent key is `""`), so CEL compares strings: `job.timeout_minutes == ""`.

- `repo`: `root_files` (the files at the repository's root), `has_requirements_txt` (a `requirements.txt` in any
  folder), `node_package_manager` (from the root `package.json`).
- `workflow`: `file`, `name`, `events`, `pull_request_types`, `pull_request_target_types`, `concurrency`,
  `concurrency_form` (`""`, `string` or `mapping`), `cancel_in_progress`, `jobs_with_concurrency`.
- `job`: `id`, `name`, `runs_on`, `runner_labels` (each runner the job may run on: its `runs-on`, or each value the
  matrix gives `${{ matrix.<key> }}`; a runner named by several labels is one entry, joined with `,`), `uses`, `concurrency`, `timeout_minutes`, `matrix`, `fail_fast`, `run_text` (every
  `run:` joined), `actions` (`owner/repo`, lowercased), `step_uses`, `service_health_intervals_ms` (each service's
  `--health-interval`, in milliseconds, where its `options` set one), `local_action_steps` (`{action, with}` for each
  step of each local composite action the job uses, one level deep) and `local_actions_unread` (the local actions
  cigen couldn't read: missing, linked, outside the repository or unparsable).
- `step`: `index`, `name`, `uses`, `action`, `ref`, `ref_major` (from the ref or a `# v4` comment), `local`, `with`,
  `run`, `comments` (the `#` comments on the step's lines), `before_actions` and `before_run` (the job's earlier
  steps).

A new fact goes in `src/analyze/facts/`, built in a fixed order: never iterate a `HashMap`. A new fact that's a list
of every file in the repository is too slow on a big one: give the rule the one answer it needs.

## Fixtures

- `fires/<case>/`: a repository (`.github/workflows/...` and any other files) where the rule must fire, and
  `expected.txt`, its findings sorted, one per line, as `<file>:<line> edits` or `<file>:<line> prompt` (a finding with
  no edits).
- `quiet/<case>/`: a repository where it must not, one case for each false positive you know of.

`tests/analyze_rules.rs` checks the findings, applies each one's edits, runs its `verify` (which must report nothing)
and checks the YAML still parses, checks the quiet cases, checks that the rule's condition, negated, misses its `fires`
cases, and checks that a rule saying cigen `generates` its fix is quiet on every fixture's generated workflows. Run it
with `cargo test --test analyze_rules`.

A change to the JSON report's shape changes `tests/golden/analyze_report.json`: refresh it with
`CIGEN_UPDATE_GOLDEN=1 cargo test --test analyze_command`, and bump `analyze::SCHEMA` when a field changes or goes
away; a new optional field doesn't bump it.

## Review checklist

- The evidence: say where the practice comes from (vendor docs, a measurement) in `references` and the PR.
- Run the rule over real repositories and read at least 20 findings before calling it `high` confidence (above). Each
  false positive you find becomes a `quiet` case.
- A new rule adds a row to the rules table in `docs/src/content/docs/analyze.md`.
- Describe other tools' ideas in your own words; never copy their rule text.
