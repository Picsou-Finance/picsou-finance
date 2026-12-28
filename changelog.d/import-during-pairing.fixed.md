- **A sync or an import no longer fails because another one ends at the same moment.** On PostgreSQL, a
  La Banque Postale or Natixis sync, or a Finary or Actual Budget import, could stop on an error while
  Picsou matched the transfers of another bank, and had to be started again. Renaming a Revolut pocket
  could fail the same way. They now wait for each other.
