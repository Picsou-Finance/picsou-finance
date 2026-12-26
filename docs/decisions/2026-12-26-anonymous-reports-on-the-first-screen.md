# ADR: The first screen proposes anonymous reports, switched on

> Date: 2026-12-26
> Status: 🟡 Proposed

## Context

Anonymous reports exist since issue #200: crashes and coarse usage counts, no identifier, scrubbed
twice. No release ever carried the address of a collector, so the switch in Settings could not move on
any installation, and nobody received anything.

Giving releases an address is not enough. The choice sits in a Settings page few people open, and an
existing instance is asked by a dialog that interrupts its first visit. The feature note also promised
"off by default, everywhere".

## Decision

1. **Official releases carry the project's collector**, compiled in from a repository variable. A build
   from source and a fork carry none. `APP_TELEMETRY_DSN` still replaces it, and `off` removes it.
2. **The screen that creates the account shows the switch, on.** It says what reports are for, that
   accounts, amounts and names are never in them, and where to stop them; the full lists are one click
   away on the same screen. The answer is saved with the account, when the person presses the button.
   Nothing is sent before.
3. **An existing instance is never switched on by an update.** It keeps the dialog and its two buttons.

## Alternatives considered

### Two buttons on the first screen, none chosen in advance

- **Pros**: the clearest agreement there is.
- **Cons**: one more decision to take before seeing the app.

### Off on the first screen

- **Pros**: keeps the old promise word for word.
- **Cons**: the switch would be passed over like the Settings one.

### On, without showing it at setup

- **Cons**: a report nobody was told about. Rejected outright.

## Reasoning

The reports are worth having only if enough installations send them, and they hold nothing about the
person or their money. The place to be honest about it is the screen everybody reads, not a Settings
page.

## Trade-offs accepted

- A switch that starts on is a weaker agreement than a button pressed for that purpose. It is accepted
  because it is visible, explained, reversible and about data that identifies nobody. Should that not
  be enough, point 2 becomes two buttons without touching the rest.
- "Off by default, everywhere" is no longer true, and the feature note says so.
- The machine that receives a report sees the address it comes from, as any server does. The interface
  says that reports do not contain it, and the collector is set up not to keep it.

## Consequences

- `GET /api/setup/status` gains `reportsAvailable`; the two routes that create the first account accept
  `shareReports`.
- The switch moves from Diagnostics to Space and system in Settings: the desktop app hides Diagnostics
  outside advanced mode, and a choice made on the first screen has to be undone where it says.
- The project hosts a collector, with the settings the promises rely on:
  [Receiving the reports](../features/telemetry.md#receiving-the-reports-maintainers).
