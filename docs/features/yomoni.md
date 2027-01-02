# Yomoni assurance-vie and PEA

> Last updated: 2026-12-29

Open **Sync -> Brokerage & Savings -> Yomoni** (or **Add account -> Brokerage & Savings -> Yomoni**)
and sign in with the email address and password used for the Yomoni customer
space. The first sync imports each supported contract as an assurance-vie or PEA
account. Subsequent syncs update its balance, net invested amount, paid-in
amount, scheduled payment and fund holdings. User edits to the account name and
opening date are preserved. Reconnecting with only previously deleted contracts returns
`NO_IMPORTABLE_CONTRACT` and does not create a new connection.

The connector supports Suravenir assurance-vie contracts and PEA held at CA Titres
(`PEA` / `CA_TITRES`), with exactly one compartment, which must be active and
discretionary (`DISCRETIONARY` / `USED`). It fetches and checks the
entire portfolio before opening the financial import transaction or replacing any holdings.

A contract of another kind is left out, and the response counts it in `skippedContracts`. The sync
returns `UNSUPPORTED_CONTRACT` when it finds no other contract, or when the contract left out already
has an account, which would otherwise go out of date in silence: deleting that account lets the others
sync again. Only the Yomoni panel shows the counts, not **Sync all** nor the
daily sync. An
unfamiliar Cognito sign-in challenge returns `AUTH_CHALLENGE`, and an incomplete
or unreconciled portfolio returns `PORTFOLIO_INCOMPLETE`, leaving prior holdings
intact.

## PEA

- **No units.** Yomoni gives the value of each fund of a managed PEA, with `numberOfShares` and
  `sharePrice` null. The holding is stored with a quantity of 0 and Yomoni's value, which no market
  quote replaces. Its ISIN still feeds the breakdown by country and sector. It has no dividend
  forecast, which needs units.
- **Idle cash.** No line states it: the account's cash is what the lines leave of the contract, at most
  10 % of it. A wider gap is taken for a missing line and returns `PORTFOLIO_INCOMPLETE` for every
  contract, so a PEA just opened or largely topped up stops the sync until the money is invested.
- **Unlisted securities.** Yomoni lists them (ISIN starting with `QS`) without counting them in the
  value of the contract. They are left out and counted in `unlistedLines`. Track them in a manual
  account.
- **Opening date.** For a transferred PEA, the date its tax age counts from
  (`peaTransfer.dateAnterioriteFiscale`).

## Session and sync status

Operations and historical provider balance series are not imported yet.

Picsou stores only the AES-256-GCM encrypted Cognito refresh token for the
member (never the password), together with `status`, `last_synced_at` and a
session `revision` that fences stale syncs against concurrent reconnects or
disconnects. On resync a changed, nonblank refresh token is encrypted and saved
against the current member and revision before reading the portfolio. This advances
the revision without changing the last successful sync time. If the read fails or
the account write rolls back, the next sync can use the replacement. An omitted or
blank replacement leaves the stored token alone.

Sync All, scheduled member syncs and MCP `get_sync_status` read the
same connection. Transient failures mark `ERROR` while keeping the stored token
for retry. A revoked or unreadable refresh token marks `REAUTH_REQUIRED` and
prompts the member to sign in again on the Yomoni tab. Disconnecting forgets the
local token and keeps imported accounts. Deleting the last linked account also
removes the connection.

The [implementation proposal](../decisions/2026-12-03-yomoni-sync.md) links the
account-holder investigation and describes the live acceptance check.
