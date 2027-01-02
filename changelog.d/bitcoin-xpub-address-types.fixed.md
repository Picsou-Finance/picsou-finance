- **A Bitcoin extended key whose addresses start with 3 or 1 no longer reads as 0 BTC.** Every
  extended public key was read as a native SegWit account (`bc1q...`). A `ypub` or
  `sh(wpkh(...))` now gives its `3...` addresses and a `pkh(...)` its `1...` ones. An `xpub`,
  which Ledger exports for every type of account, is checked for all three. If you had added
  those addresses one by one next to the key, remove them, or they are counted twice.
