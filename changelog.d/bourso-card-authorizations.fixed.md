- **BoursoBank card payments are no longer counted twice.** A card payment still pending at the
  bank was imported, then imported again once booked, under a new identifier and a cleaned-up
  label. Only the booked operation is imported now. Duplicates already imported stay until you
  delete them.
