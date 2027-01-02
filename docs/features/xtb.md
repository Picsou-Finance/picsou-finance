# Feature: XTB (PEA and trading accounts)

> Last updated: 2026-12-30

## Context

Imports the member's XTB PEA and trading accounts with their share and ETF positions, read-only. XTB has no
public API any more, see [the decision](../decisions/2026-12-30-xtb-remote-browser-login.md).

**Checked on a real account:** one PEA in euros with its position, cash and total.
**Not checked:** a trading account that holds shares, an account in another currency, several PEAs.

## How it works

```
XtbPanel → POST /api/xtb/auth/initiate {login, password, remember} → xtb-auth /remote/initiate
             (Xvnc + Firefox on xstation5.xtb.com, the login typed over VNC)
         → POST /api/xtb/auth/complete {processId, code} → xtb-auth /remote/complete, when XTB sends a code
         → the ticket is encrypted, a sync is queued
sync     → xtb-auth POST /accounts {sessionState} → validation → accounts, holdings, daily snapshot
         → ticket expired and login remembered: /remote/initiate again, once, then /accounts
```

### Sign-in

`signin.py` types as AMEX's re-login does ([AMEX](amex-sidecar.md)): key presses over VNC into a plain Firefox, the
position of each field read from Firefox's accessibility tree. It only types into a field of
`https://xstation5.xtb.com`. It then follows XTB's steps:

| XTB shows | The sidecar |
|---|---|
| Firefox's terms of use (new profile) | clicks "Continue" |
| The sign-in form | types the login, once |
| "incorrect" next to the form | ends with `INVALID_CREDENTIALS` |
| The code page | answers `mfaRequired` and waits, 10 minutes at most |
| The code page again, with an error | `INVALID_OTP`, and waits for another code |
| Trust this browser? | adds it under the name "Picsou" when the login is remembered, else signs in once |
| Anything else, for 60 s | ends with `UPSTREAM_UNAVAILABLE` and logs the ids of the page's fields |

The sign-in is over when the profile holds the `CASTGT` cookie (`CASTGC` in older versions) and XTB exchanges it for
a service ticket. Firefox is then closed. The profile stays on the `xtb-profiles` volume until the member disconnects.

**Remembered login.** Off by default. The e-mail and the password are stored encrypted with the session, and a sync
that finds the ticket expired signs in again, once. It gives up, with `SESSION_EXPIRED`, when XTB asks for a code or
answers in a way the sidecar does not recognise. A refused password is erased. At most three such sign-ins per
hour and member, and none while the member is typing a code. Disconnecting erases the login and the Firefox profile;
the browser stays in the member's list at XTB, where they can remove it.

### Reading

`POST /accounts` then reads, with that ticket:

| Source | Accounts | What is read |
|---|---|---|
| `wss://api5reala.x-station.eu` | Trading | Open share positions, symbols, balance |
| `https://ipax.xtb.com` (gRPC-Web) | PEA | List of the PEAs, balance, positions |

Demo and archived accounts are left out.

### What is imported

- **Account types**: a PEA becomes `PEA`, a trading account `COMPTE_TITRES`. XTB opens a trading account with
  every PEA: it is only created in Picsou once it holds something, and then followed even at zero.
- **Amounts**: everything is stored in euros. An account in another currency uses the day's rate, and the import
  stops when there is none. A line's cost is its value times the ratio of XTB's two prices, both in the
  instrument's currency, so it needs no rate.
- **Tickers**: XTB gives no ISIN. The country suffix becomes the exchange suffix the price sources use
  (`ABC.FR` → `ABC.PA`). An unknown suffix is kept, and the line keeps XTB's value.
- **CFDs** are not listed as holdings. Their profit or loss is in the cash of the account.

XTB is provider-valued (`PROVIDER_VALUED`): a market quote that contradicts XTB's own value of a line is dropped.

### Key files

- `services/xtb-auth/`: `remote.py` (sign-in routes), `signin.py` (typing), `session.py` (ticket), `protocol.py` and `portfolio.py` (trading),
  `ipax.py` and `pea.py` (PEA)
- `backend-rs/src/connectors/xtb/`: `login.rs` (sign-in, remembered login), `sync.rs` (validation, write)
- `frontend/src/components/sync/XtbPanel.tsx`

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Refuse the whole answer when one account cannot be read | A missing PEA would look like a closed one | Import what was read |
| A small protobuf decoder in `ipax.py` | Four messages, a dozen fields | A protobuf dependency and generated code |
| Compare the positions with XTB's market value (2 %, at least 5) | Prices move between the two reads | An exact match, which fails while markets are open |

## Gotchas / Pitfalls

- **The ticket can also trade.** Never add an order message to the sidecar. `ipax.METHODS` is the list of calls it
  may make, and a test fails when it changes.
- **The session is short** (a few hours). Without a remembered login, the nightly sync reports it as expired and
  does not retry until the member signs in again.
- **`signin.py` depends on the ids of XTB's page** (`login`, `otpCode`, `2faAddToTrustedButton`…). When a sign-in
  stops on an unknown step, its log line lists the ids found.
- **The steps after the code come from reading XTB's page code**, not from a real sign-in yet.
- **The PEA list needs the token of the trading account that owns it.** The token of the person is refused.
- **Other tax wrappers** (IKE, IKZE, ISA) are skipped and logged by type: nobody has checked them.
- **Picsou Desktop** cannot sign in to XTB: it ships neither Firefox nor Xvnc.
- Past operations and dividends are not imported.

## Tests

- `services/xtb-auth/test_*.py`: sign-in, both protocols, partial answers, sidecar key, Firefox policy
- `backend-rs/tests/integration/connectors/xtb.rs`
- `frontend/src/components/sync/XtbPanel.test.tsx`

Every fixture is synthetic.
