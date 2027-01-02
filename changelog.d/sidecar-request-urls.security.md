- **The DEGIRO session no longer reaches the container logs.** The sidecars wrote the address of
  each bank request at INFO level, and DEGIRO carries its session in that address. No sidecar logs
  request addresses any more. Delete the old `degiro-auth` logs if other people can read them.
