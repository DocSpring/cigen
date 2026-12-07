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
- `category` (`speed`, `cost`, `cache`, `reliability` or `hygiene`), `providers` (`[github]`), `cigen` (`generates` when cigen's
  generated CI does it out of the box, else `recommends`).
- `impact`, `confidence`: `low`, `medium` or `high`. `high` confidence means an agent may apply the edits without
  judgment: they fix exactly what was found, every time. A guess (a timeout's length, whether a script reads history)
  is `low`.
- `assurance`: `lower` when the fix runs fewer checks (skipping, narrower triggers, `fail-fast`); a person decides
  those, and `--fix-safe` never applies them. A fix must never be able to cause a false skip: point skip-related
  findings at cigen's last-pass skipping, never at a narrower `paths:` filter.
- `detection`: `static` (files only). `history` and `online` rules are listed in `skipped_rules` until cigen reads git
  history and the CI's API.
- `scope`: `workflow`, `job` or `step`, the place a finding is about.
- `when` and `fires`: CEL. `when` picks the places the rule applies to; `fires` is true where the practice is missing.
- `evidence`: `at`, a path from the scope's node to the line to show, and `text`, a template.
- `fix.edits`: `set` (with `value`, and `before: <sibling key>` to place it), `remove` and `pin`, each with a `path` from
  the scope's node and an optional CEL `when`. `fix.prompt`: what an agent does when it can't apply the edits.
- `verify`: commands to run after the fix, with `expect: no_findings` or `exit0`.

Templates use `%{expr}`, not `${{ }}`, so GitHub expressions in values stay literal.

## Facts

Every scalar is a string (an absent key is `""`), so CEL compares strings: `job.timeout_minutes == ""`.

- `repo`: `files` (every file, slash-separated), `node_package_manager` (from the root `package.json`).
- `workflow`: `file`, `name`, `events`, `concurrency`, `cancel_in_progress`, `jobs_with_concurrency`.
- `job`: `id`, `name`, `runs_on`, `uses`, `concurrency`, `timeout_minutes`, `matrix`, `fail_fast`, `run_text` (every
  `run:` joined), `actions` (`owner/repo`, lowercased), `step_uses`.
- `step`: `index`, `name`, `uses`, `action`, `ref`, `ref_major` (from the ref or a `# v4` comment), `local`, `with`,
  `run`, `comments` (the `#` comments on the step's lines).

A new fact goes in `src/analyze/facts.rs`, built in a fixed order: never iterate a `HashMap`.

## Fixtures

- `fires/<case>/`: a repository (`.github/workflows/...` and any other files) where the rule must fire, and
  `expected.txt`, the finding ids, sorted, one per line.
- `quiet/<case>/`: a repository where it must not, one case for each false positive you know of.

`tests/analyze_rules.rs` checks the ids, applies each finding's edits and checks the finding is gone and the YAML
still parses, checks the quiet cases, and checks that the rule's condition, negated, misses its `fires` cases. Run it
with `cargo test --test analyze_rules`.

## Review checklist

- The evidence: say where the practice comes from (vendor docs, a measurement) in `references` and the PR.
- Run the rule over real repositories and read every finding before calling it `high` confidence. Each false positive
  you find becomes a `quiet` case.
- Describe other tools' ideas in your own words; never copy their rule text.
