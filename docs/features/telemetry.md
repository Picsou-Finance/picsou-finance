# Feature: Anonymous reports & privacy

> Last updated: 2026-12-27
> Status: ✅ Implemented (issue #200)

## Context

Picsou is self-hosted and handles household finances. Error reports and coarse usage counts help
the maintainers find crashes and see which screens matter, but only if they carry **no financial or
personal data** and only where an admin was asked. The collector is a self-hosted
[GlitchTip](https://glitchtip.com/) speaking the Sentry protocol. Why the first screen asks, and how:
[ADR 2026-12-26](../decisions/2026-12-26-anonymous-reports-on-the-first-screen.md).

## Summary

- **Nothing before an answer.** No SDK is loaded and nothing is sent until the instance has an
  answer: the question of the screen that creates the account, or the dialog an existing instance
  gets. "No answer yet" counts as no.
- **Two equal buttons, *Share* and *No thanks*.** Nothing is chosen in advance and neither stands out.
  The first screen waits for an answer, with what is shared and what never is one click away on it.
- **No collector, no reports.** An official release carries the address of the project's collector.
  A build from source or a fork carries none, and `APP_TELEMETRY_DSN=off` removes it anywhere: no SDK,
  no question, and the tunnel endpoint drops everything.
- **Allowlist, not denylist.** Only the fields listed below leave the instance; every kept string is
  scrubbed again. Scrubbing runs twice: in the browser (`beforeSend`) and again on the Picsou server
  before forwarding.
- **No identifier at all.** No user, no device id, no session id, no anonymous id.
- **The browser never talks to GlitchTip.** Browser events go through the Picsou backend
  (`POST /api/telemetry/tunnel`), which re-scrubs and forwards them, and the CSP keeps
  `connect-src 'self'`.
- **No IP address in a report.** The connection itself comes from the Picsou server, which on the
  desktop app and at home is the person's own internet address: a report cannot hide it from the
  machine that receives it. The interface therefore says that reports do not contain it, never that
  nobody sees it, and the collector is set up not to keep it (below).

## Consent

Consent is an **instance** setting (one household, one choice), stored in `app_setting` under
`telemetry.consent` with values `ENABLED` / `DISABLED`. A missing row is `UNSET` and behaves as
disabled.

- **First screen.** `GET /api/setup/status` says `reportsAvailable: true` while setup is open and a
  collector is known. The desktop welcome screen and the wizard's account step then ask « Partager
  des rapports anonymes ? » (`ReportsChoice`): a radio group drawn as two equal buttons, none
  chosen, with what is shared and never shared folded under it. Sent without an answer, the screen
  says so under the buttons and puts the focus on the first one; the account is not created. The
  answer travels with the account (`shareReports` on `POST /api/setup/admin` and
  `POST /api/setup/desktop-quick-start`) and is saved right after it (in the same transaction on
  desktop).
  Without a collector the question is absent, and an answer sent anyway is dropped rather than kept
  for a collector that may come later.
- **Prompt.** When a collector is known and consent is `UNSET`, an admin sees a one-time dialog on
  their next visit. This is an instance set up before the first screen asked, or one whose first
  admin came from single sign-on: it is never switched on without an answer. The dialog lists what
  is shared and what never is, with the two buttons of the first screen: *Share* / *No thanks*, same
  size and same look, unlike the actions of other dialogs, where the primary one stands out.
  Members never see it. Closing it without answering keeps it `UNSET` (off) and asks again on the
  next page load or the next sign-in. That closed state lives in the app store
  (`telemetryConsentDismissed`, not persisted), so dialogs that wait for this one, such as the
  instance-status alert, follow its real visibility. In demo mode it never shows. It is an Astryx
  dialog: only the chosen button spins while the choice saves, and a failed save is said inside
  the dialog, which stays open for another try.
- **Settings.** *Settings → Space and system → « Aider à améliorer Picsou »* has an Astryx switch that
  saves as it moves, shown to administrators. It used to be under Diagnostics, which the desktop app
  hides until advanced mode is on: a choice proposed on the first screen could not be taken back
  where that screen says. The card is left out when no DSN is configured, instead of a switch nobody
  can move. The hint says the choice applies to the whole installation. While the
  change saves, the switch shows the new position and stays busy until the settings come back; a
  refused change is said in a notification and the switch returns to the saved position. Turning
  it off takes effect immediately: the browser closes its SDK on the spot and the server cancels
  what it was still forwarding. The lists under the switch, folded as on the first screen, are the same component as in the other two
  places (`ReportsDisclosure`), so no two of them promise different things.
- **Enabling without a DSN** is refused (`409`): consent given to a collector that does not exist
  yet must not silently activate once one is configured.

Effective state = a collector is known **and** consent is `ENABLED`.

## What is collected

Errors, from the browser only (the Rust server reports none of its own):

- Exception type, module and sanitized stack frames. Exception messages are dropped entirely:
  regex scrubbing cannot reliably remove names, merchant names or account labels from free text.
- Only the fixed usage messages `page_view` and `feature_used` are retained; arbitrary event
  messages and formatted log messages are not collected.
- Stack frames: file path (query stripped, ids templated), function, module, line, column, in-app.
  No local variables, no source context lines.
- Mechanism (`type`, `handled`).
- App release (`APP_VERSION`), environment (`APP_TELEMETRY_ENVIRONMENT`, default `production`),
  platform, level, logger, timestamp, event id.
- Coarse context: OS name, browser name, runtime name and version.

Usage (browser only, no payload):

- **Page views**: one `page_view` message per route change, tagged with the route **template**
  (`/accounts/:id`, never `/accounts/123`). Unknown routes are reported as `not-found`.
- **Feature usage**: one `feature_used` message tagged with an event name from a closed list
  (`sync_triggered`, `export_downloaded`, `goal_created`, `budget_viewed`).

Tags are allowlisted: `route`, `event`, `feature`, and keys starting with `ab.` (reserved for the
1.2 A/B tests). Values are scrubbed and capped at 64 characters. The tunnel also enforces the
closed lists server-side: a `feature` outside the four names above, a `route` that is not a route
template, or an `event` / `ab.*` value outside `[A-Za-z0-9_.-]` is dropped.

## What is never sent

Amounts, balances, transactions, labels, account or bank names, IBANs, card numbers, emails, user
names, holdings, goals, budgets, tokens, cookies, headers, request or response bodies, query strings,
IP addresses, session replays, breadcrumbs (DOM text, console, fetch), `extra`, `user`, `request`,
`server_name`, `modules`, `debug_meta`.

Concretely, the SDKs are configured so most of this is never produced in the first place:

- Browser (`@sentry/react`, loaded with a dynamic `import()` only after consent): no default
  integrations (no breadcrumbs, no tracing, no replay, no session tracking, no HTTP context); only
  the global error handlers and linked errors. `dataCollection` disables user info, cookies,
  headers, bodies, query params, frame variables and context lines. `attachStacktrace: false`
  (otherwise every usage message carries a synthetic stack and is stored as an error),
  `maxBreadcrumbs: 0`,
  `beforeBreadcrumb` drops everything, client reports off.
Whatever the SDK still produces is then rebuilt from the allowlist; an unknown field added by a
future SDK version is dropped by default.

## Scrubbing rules

Applied identically in `frontend/src/lib/telemetry-scrub.ts` and
`backend-rs/src/admin/telemetry/scrubber.rs` to every kept string:

| Pattern | Replacement |
|---|---|
| IBAN (`FR76 3000 6000 …`) | `[iban]` |
| Card number (13–19 digits, spaces/dashes allowed) | `[card]` |
| Email | `[email]` |
| `Bearer …`, JWT (`eyJ….….…`), `key=`/`token=`/`password=`/`secret=` values | `[token]` |
| IPv4 address | `[ip]` |
| Amount with decimals or currency (`1 234,56 €`, `€12.50`, `12.50 EUR`, `1500 euros`) | `[amount]` |
| Any other number of 4+ digits | `[n]` |
| URL | origin, query and fragment removed; numeric / UUID / long hex or base64 segments → `:id` |

The server runs these rules while it answers the tunnel's request, so they must stay linear on hostile
input: a pattern may only start a match at a token boundary (lookbehind) and uses possessive
quantifiers where backtracking buys nothing. Each field is also cut to twice its final maximum
*before* scrubbing, dropping the partial token at the cut so a cut email or IBAN leaves no fragment.

## Server-side tunnel

`POST /api/telemetry/tunnel` (any authenticated user, same-origin CSRF rules as the rest of the
API, max 200 KB → `413`):

- Answers `204` and forwards nothing unless telemetry is effectively enabled.
- Keeps only `event` items (max 5 per envelope); sessions, replays, attachments, transactions and
  client reports are dropped. Each event is re-scrubbed.
- Rebuilds the envelope header with the **configured** DSN and `sent_at` only. The DSN sent by the
  client is ignored, so the tunnel can never be used to reach another host. Redirects are not
  followed.
- Forwards to `<scheme>://<host>/api/<project>/envelope/` with
  `X-Sentry-Auth: Sentry sentry_version=7, sentry_key=<key>, sentry_client=picsou-tunnel`.
- Limits each authenticated principal to 30 requests per minute before reading the body.
- Uses asynchronous HTTP sends, with at most 16 in flight and no waiting queue. Disabling
  consent or shutting down cancels pending sends. Rate-limit or capacity overflow answers
  `429` with `Retry-After: 60`; the request timeout remains five seconds.
- Forward failures are logged at `ERROR` and swallowed (`204`), so the endpoint is not an oracle.
- Parser failures log a fixed identifier only, never an excerpt of the event.
- Envelope parsing uses a bounded byte-buffer cursor. Declared lengths must be exact integers
  within the remaining bytes; fractional, overflowing or truncated lengths reject the envelope
  without forwarding earlier events. Collector credentials are bound from server configuration
  before any client-envelope-dependent branch.

## API

| Method | Path | Who | Notes |
|---|---|---|---|
| `GET` | `/api/setup/status` | public | `reportsAvailable: true` before setup, when a collector is known |
| `POST` | `/api/setup/admin`, `/api/setup/desktop-quick-start` | public | optional `shareReports: boolean` |
| `GET` | `/api/telemetry/config` | authenticated | `{enabled, dsn, environment, release, available, consent}`; `dsn` is `null` unless enabled. When enabled, every signed-in member sees the DSN: its public key is not a secret by Sentry design, but it reveals which collector host is used |
| `POST` | `/api/telemetry/tunnel` | authenticated | Sentry envelope, see above |
| `GET` | `/api/admin/settings` | admin | gains `telemetry: {available, consent}` |
| `PUT` | `/api/admin/settings/telemetry` | admin | `{enabled: boolean}` → `204`; `409` without DSN |

## Configuration

| Env var | Default | Effect |
|---|---|---|
| `APP_TELEMETRY_DSN` | empty | Empty = the collector of the build, if it has one. A DSN = your own collector (`https` is recommended; `http` is accepted, operator's choice). Anything else, such as `off` = no collector, feature fully inactive |
| `APP_TELEMETRY_ENVIRONMENT` | `production` | Environment tag |
| `APP_VERSION` | `dev` | Release tag (already used for the version display) |

The build's collector is `PICSOU_TELEMETRY_DSN`, read **at compile time** (`option_env!` in
`config.rs`). `docker.yml` and `desktop-release.yml` fill it from the repository variable of the same
name, so a fork, which does not inherit variables, ships none. A DSN only allows sending: it opens no
access to what was received.

## Code map

- Backend: `config.rs` (`telemetry_dsn`), `admin/telemetry/mod.rs` (consent, configuration, tunnel),
  `admin/telemetry/scrubber.rs`, `admin/telemetry/envelope.rs` (DSN and envelope),
  `setup_auth/setup.rs` and `setup_auth/desktop.rs` (the first choice).
- Frontend: `lib/telemetry.ts` (SDK lifecycle, `trackPageView`, `trackFeature`),
  `lib/telemetry-scrub.ts`, `components/shared/TelemetryRuntime.tsx` (init/shutdown + page views),
  `components/shared/ReportsDisclosure.tsx` (the lists), `pages/setup/components/ReportsChoice.tsx`,
  `components/shared/TelemetryConsentDialog.tsx`, `pages/admin/sections/TelemetrySection.tsx`,
  capture in `ErrorBoundary`.
- Demo mode: `GET /telemetry/config` always answers disabled; nothing is ever sent.

## Tests

- The first choice is saved with the account, and dropped without a collector:
  `foundation/setup.rs`, `foundation/desktop_mode.rs`, `SetupStepAdmin.test.tsx`,
  `DesktopWelcomeStep.test.tsx`.
- Which collector wins between the operator's, the build's and `off`: `config.rs`.
- No event without consent / without a collector: `telemetry.test.ts` (SDK module never even
  imported), `TelemetryRuntime.test.tsx`, `admin.rs` (`telemetry_needs_a_dsn_and_consent`,
  `the_tunnel_forwards_scrubbed_events_to_the_configured_collector`).
- Scrubbing and route templates: `scrubber.rs`, `envelope.rs`, `telemetry-scrub.test.ts`.
- The consent prompt: shown only to an admin with a collector and no answer, each answer saved, a
  failed save said in the dialog: `TelemetryConsentDialog.test.tsx`.
- The settings switch: unmovable and explained without a collector, each position saved, the SDK shut
  down on turning off, a refused change said and undone: `TelemetrySection.test.tsx`.

## Receiving the reports (maintainers)

Reports arrive in GlitchTip, a web application the project hosts. Nothing arrives by email or in
Picsou itself: a maintainer signs in to GlitchTip and reads two kinds of entries, **errors** (grouped
by crash, with the version, the system and the number of times it happened) and the two counters
`page_view` and `feature_used`, filtered by their `route` or `feature` tag.

1. **Host it** on its own subdomain, following the
   [installation guide](https://glitchtip.com/documentation/install): one container and PostgreSQL,
   512 MB of memory. Set `ENABLE_USER_REGISTRATION=false`.
2. **Create** the organization, then one project (platform: React). Its settings show the **DSN**.
3. **Give it to the releases**: `gh variable set PICSOU_TELEMETRY_DSN` in this repository. The next
   Docker image and desktop release carry it; versions already installed never will.
4. **Check** on a test instance: accept the reports, open two pages, find the two `page_view`.

What the interface promises depends on how the collector is set up, so these are part of the
installation, not options:

- **Keep no IP address.** GlitchTip writes the address of the connection on each event, shortened
  when *Scrub IP addresses* is on. Turn that on for the organization, and do not let the reverse
  proxy pass the address on (no `X-Forwarded-For`, no `X-Real-IP`): GlitchTip then only sees the
  proxy's private address and stores none. Turn the proxy's access log off for this host.
- **Keep reports briefly**: `GLITCHTIP_RETENTION_DAYS=30`. They carry no identifier to erase one
  person's by.
- **Limit the flow**: the DSN is public by nature, so anyone can send junk with it. Lower the
  project's event throttle if that happens; a new key in the next release replaces a spoiled one.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| One allowlist over JSON, in `beforeSend` and again in the tunnel | A field added by a future SDK version is dropped by default | Nulling the fields known to be sensitive (denylist, drifts) |
| The project's collector compiled into official builds | The switch works without any setup, and a fork cannot report to a server its owner did not choose | A DSN written in the source (every fork and dev build would report here) |
| Consent in `app_setting` | Instance-wide choice, no migration | A per-user column |
| No redirects followed, 5 s timeout | The envelope may only ever reach the configured host | The HTTP client's defaults |
| Enabling without a DSN → `409` | Consent must not silently activate once a collector is configured later | Storing the consent anyway |

## Gotchas / Pitfalls

- `dsn` is always present in `GET /api/telemetry/config`, `null` unless reports are on.
- A compile-time variable is invisible at run time: to know which collector a build carries, read
  `available` in the settings, not the environment.
- Consent and DSN are re-read on every call; there is no cache to invalidate.
- The consent prompt reads the lightweight telemetry configuration rather than admin settings.
  Browser config follows the shared stale-time policy and is invalidated after consent changes.
- Runtime cleanup closes the browser SDK on logout/unmount, including pending imports. New
  initialization waits at most one second for the old client to close. Shutdown synchronously
  disables and detaches the client, drops queued events through session gates and aborts in-flight
  fetches before closing, so a stalled collector cannot block re-enabling. Bytes already delivered
  before revocation cannot be recalled.
- The budget overview emits `budget_viewed` once per mount, with no financial payload, through
  the same consent-gated tracking helper.
- The tunnel reads the body by hand (browser SDK sends `text/plain`), caps it at 200 KB, and never
  trusts the `dsn` in the incoming envelope header.

## Follow-up (1.2)

A/B variants will be attached as `ab.<experiment>=<variant>` tags on the same usage events, under
the same consent. Whether GlitchTip tags are enough for A/B analysis, or a privacy-first analytics
tool is added beside it, is still to be decided.
