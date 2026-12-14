### Skipping

- A `}}` inside a quoted string in an expression (`${{ format('{0}}}', needs.test.result) }}`) no longer hides the
  `needs` read after it, so a mixed-OS matrix that job reads stays whole.
- The warning for a mixed-OS matrix left whole because a part has a step cigen can't read suggests `shell: bash` or
  `trust_inputs`, rather than a cigen `matrix:`, which hits the same refusal.
