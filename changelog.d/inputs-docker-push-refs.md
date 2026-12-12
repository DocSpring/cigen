### Skipping

- Strict reading takes a quoted value cigen can't see as the argument of `docker push` and `docker image push`, since
  it's an image reference. So `docker build -t "$IMAGE" . && docker push "$IMAGE"` no longer needs `trust_inputs`.
  Every other docker command is still refused with such a value.
