- **Yomoni: managed PEA (#894).** The Yomoni connector now imports a PEA in discretionary management,
  at the value Yomoni gives it, next to Suravenir life insurance. The unlisted securities a PEA may
  hold are left out, since Yomoni does not count them in that value, and the Yomoni screen says how
  many.
- **Yomoni: one unsupported contract no longer blocks the others (#894).** Contracts Picsou cannot
  read yet are left out and counted in a message, unless their account was already imported: the sync
  then fails rather than leaving it out of date.
