# Feature: Société Générale (SG) sync

> Last updated: 2026-12-27

## Context

Enable Banking reaches Société Générale payment accounts only. This connector also reads regulated
savings (`Livret A` and `LDDS`) and Sogecap life insurance (`ASSURANCE_VIE`); opt-in credential
renewal and verified securities/LEP support follow in separate slices (#1141).

## Terms of use warning

Before the member connects, the Société Générale panel displays a clear notice stating that the
bank's terms of use restrict automated access, that connecting is the member's own choice, and that
the bank may block online access. The member must tick a confirmation checkbox before any sign-in
request is sent.

## How it works

1. The member confirms the terms notice and types the client number (8 digits) and secret code
   (6 digits). The backend forwards them once to `sg-auth` and stores neither.
2. `sg-auth` opens the bank's own login page in Chromium, reads the shuffled keypad and clicks the
   digits: the page's script builds the sign-in request. The code is submitted exactly once.
3. The sidecar asks for approval in the SG mobile app and `/api/sg/auth/complete` waits for it
   (120 s). It then reads the account list (and Sogecap life-insurance supports) in the same
   browser.
4. Only the `sg.fr` cookies are kept, encrypted, in `sidecar_session` (`SOCIETE_GENERALE`).

### Data source

| Data | Source |
|---|---|
| Accounts and balances | `/icd/cbo/data/liste-prestation-v2-authsec.json` |
| Life insurance (modern API) | `/icd/avd/data/api/v1/prestation-assurance-vie-authsec.json`, `contrat-assurance-vie-authsec.json`, `performances-authsec.json` |
| Life insurance (older Sogecap page) | `/restitution/cns_detailPrestation.html` → `/asv/AVI/asvcns20a.html` |

### Mapping

- Products imported: `COMPTE_COURANT` (`CHECKING`), `LIVRETA` (`LIVRET_A`), `LDD` (`LDDS`), and
  life-insurance contracts flagged with `assuranceVie: true` (`ASSURANCE_VIE`).
- All other products (including `LEP` and securities accounts) remain listed in `unsupported` and
  left alone until verified by holders.
- Accounts held as a legal representative are imported with ` (représentation)` in their name.
- External ids: `sg_<number>`.
- Life-insurance supports:
  - Euro funds (without unit counts or NAVs) are modelled in `1 EUR` units (`quantity = value`,
    `unitPrice = 1`), matching CORUM Life.
  - Supports are stored with ticker `SG-LIFE-<code>` and no ISIN so market quotes never replace
    the insurer's valuation.
  - Support values must reconcile with the contract balance within the shared line tolerance
    (`lines_close`: `max(0.05 EUR, 0.01 EUR * line_count)`).
  - If Sogecap valuation details are temporarily unavailable (for example during a nightly
    maintenance window), the sidecar still returns the contract with its balance from the account
    list and `snapshotComplete: false`. The backend updates the balance, preserves existing
    holdings and cost basis untouched, and syncs all other accounts normally.
- A deleted account is never recreated; an account previously imported by SG that a complete
  snapshot no longer lists is closed at 0 (clearing holdings on closed life-insurance contracts).

### Enable Banking deduplication

Payment (`CHECKING`) accounts already imported through Enable Banking in Société Générale's
provider family are adopted in place rather than duplicated:

- If SG provides an IBAN, it is stored after mod-97 checksum validation and matched directly.
- Otherwise, the 11-character account number is matched against positions 15..=25 of the member's
  27-character French IBANs (`FRkk BBBBB GGGGG CCCCCCCCCCC KK`) on non-manual payment accounts in
  SG's provider family.
- Adoption sets `external_account_id` (`sg_<number>`) and `provider` (`Société Générale`), keeps
  any existing `logo_url`, never resurrects a soft-deleted account, and picks the lowest `id` if
  two rows match.
- The lookup runs on every sync because Enable Banking rewrites `external_account_id` on its own
  sync.

### Safety

A keypad that does not read as exactly the ten digits stops before anything is sent. A refused
sign-in is never retried (the bank blocks access after a few errors). Any account-list or session
refusal after login is reported as `SESSION_EXPIRED` (never swallowed by the Sogecap fallback).
The auxiliary tab opened for the older Sogecap supports page is closed with a bounded timeout.

## Verification boundary

- **Live-verified on one real account:** sign-in with SG app approval, current accounts, Livret A,
  LDDS, Sogecap life insurance (euro fund + unit-linked supports and balance-only fallback when
  supports are unavailable), and session expiry detection (`niv_auth_insuff`).
- **Pending live verification by a holder:** `LEP` and securities lines (kept in `unsupported`
  until a holder reports field names and counts in #1141).

## Tests

- `services/sg-auth/test_*.py` (synthetic JSON answers, Sogecap supports table, fallback and tab
  lifecycle, and fake browser lifecycle).
- `backend-rs/tests/integration/connectors/sg.rs` (synthetic HTTP fixtures, synthetic IBANs, life
  insurance holdings, and balance-only fallback).
- `frontend/src/components/sync/SgPanel.test.tsx` (mandatory terms confirmation).

## References

The open-source woob `societegenerale` module (LGPL) was read as documentation; no code was copied.
