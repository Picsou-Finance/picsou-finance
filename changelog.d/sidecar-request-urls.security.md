- **The DEGIRO session no longer reaches the container logs.** The sidecars wrote the address of
  each bank request at INFO level, and DEGIRO carries its session in that address. No sidecar logs
  request addresses any more. Delete the old `degiro-auth` logs if other people can read them.
- **A failed bank sign-in no longer risks writing what was typed to the logs.** When a bank's page
  stopped answering, the error of the sidecar's browser could repeat the customer number or the password it
  was typing. The sidecars now keep the place and the kind of each error, without what it quotes.
  DEGIRO's answers, which name the account holder and the products held, are not logged either.
