### Skipping

- Strict reading takes a quoted value cigen can't see as an argument of `docker push`, `pull` and `tag` (and
  `docker image push`, `pull` and `tag`, and `podman`'s), since their arguments are image references. So
  `docker build -t "$IMAGE" . && docker push "$IMAGE"` no longer needs `trust_inputs`. `docker run`, `exec` and `cp`
  are still refused with such a value.
