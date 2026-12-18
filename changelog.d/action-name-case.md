### Skipping

- An action's name is matched in any case everywhere cigen recognises one, as GitHub resolves it
  ([#475](https://github.com/DocSpring/cigen/issues/475)). Restores, checkouts and uploads already were (#668). Now
  `Actions/Checkout` and `Actions/Cache` also count as quiet post steps after an unseen `docker pull`, so they no
  longer make a later read always run.
