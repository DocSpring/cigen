### Skipping

- `trust_inputs` on a step that uses an image pulled by a reference cigen can't see covers that use, so the job keeps
  its hash (#857). Before, the job ran every time, though the step's own refusals were excused. The trust covers that
  step alone: an untrusted step or an action after the pull still makes the job run every time.
