# ADR: XTB through a hidden Firefox and xStation's own protocols

> Date: 2026-12-30
> Status: ✅ Active

## Context

XTB closed its public API (xAPI) on 2025-03-14, and it is not covered by PSD2: a PEA or a trading account is
not a payment account. What remains is xStation 5, the web app. Its sign-in page runs an anti-bot script. After
the sign-in, the app only needs the ticket held by one cookie, which lasts a few hours.

## Decision

- **The member types their login in Picsou**, and the sidecar types it on XTB's page in a Firefox no one sees: key
  presses over VNC, no automation protocol, as AMEX's re-login ([AMEX decision](2026-11-26-amex-remote-browser-login.md)).
  The typing and page-reading code moves from `amex-auth` to the shared kit. The code XTB sends is typed the same way.
- **The login is stored only when the member asks**, encrypted, to sign in again when the ticket expires. This
  Firefox then joins the member's trusted browsers at XTB, so that XTB asks it for no code.
- **The ticket is the session.** It is encrypted in `sidecar_session` like any other session state.
- **The figures come from the two protocols xStation itself uses**, without a browser: its WebSocket for the
  trading accounts, and its gRPC-Web API for the PEA, which the WebSocket does not list.
- **Reading only.** The ticket could also place orders. The sidecar holds no message that does: the gRPC client
  refuses any method outside a list of four reads.
- **No Picsou Desktop login for now.** The desktop WebView bridge is separate code, and nobody has run XTB in it.

## Alternatives considered

### Showing the remote Firefox to the member

- **Pros**: Picsou never sees the password, and a change of XTB's page breaks nothing.
- **Cons**: a browser inside a page is awkward, on a phone above all, and every expired session needs the member. A
  first version worked this way.

### Reading the figures from the xStation page

- **Pros**: no protocol to decode.
- **Cons**: needs a browser at every sync, and a screen layout changes more often than a data format.

## Reasoning

A form is how every other broker connects in Picsou. With a made-up login, XTB answered the typed form as it answers a
person: a wrong e-mail or password, no challenge. Reading with the protocols of the app keeps a sync to about two
seconds and no browser while the ticket lives.

## Trade-offs accepted

- A remembered login gives access to trading. It is opt-in, encrypted, and never typed outside XTB's page.
- The sign-in depends on the ids of XTB's page. An unknown step ends in an error, never in a guess.
- Both protocols are undocumented. A change ends in `UPSTREAM_FORMAT_CHANGED` and leaves the data untouched.

## Consequences

One more opt-in sidecar (`xtb-auth`), one more network pair and one more volume of Firefox profiles.
See [the feature note](../features/xtb.md).
