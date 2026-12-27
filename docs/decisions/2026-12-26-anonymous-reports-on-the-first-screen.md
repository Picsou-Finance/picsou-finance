# ADR: The first screen asks about anonymous reports, with two equal buttons

> Date: 2026-12-26, decided on 2026-12-27
> Status: ✅ Active

## Context

Anonymous reports exist since issue #200: crashes and coarse usage counts, no identifier, scrubbed
twice. No release ever carried the address of a collector, so the switch in Settings could not move on
any installation, and nobody received anything.

Giving releases an address is not enough. The choice sits in a Settings page few people open, and an
existing instance is asked by a dialog that interrupts its first visit.

## Decision

1. **Official releases carry the project's collector**, compiled in from a repository variable. A build
   from source and a fork carry none. `APP_TELEMETRY_DSN` still replaces it, and `off` removes it.
2. **The screen that creates the account asks the question, with two buttons: *Share* and *No thanks*.**
   Same size, same look, none chosen in advance. The screen cannot be sent without an answer. It says
   what reports are for, that accounts, amounts and names are never in them, and where to change one's
   mind; the full lists are one click away on the same screen. The answer is saved with the account.
   Nothing is sent before.
3. **An existing instance is never switched on by an update.** It keeps the dialog, whose two buttons
   now read and look the same as those of the first screen.

## Alternatives considered

### A switch on the first screen, on until turned off

- **Pros**: more reports; one decision less before seeing the app.
- **Cons**: a yes that nobody gave. It is weaker consent under the GDPR than an active choice, and it
  breaks the "off by default" promise in an app that holds people's finances. Built first, then
  rejected by the maintainer.

### A switch on the first screen, off until turned on

- **Pros**: keeps the old promise word for word.
- **Cons**: passed over like the one in Settings.

### An optional question, skipped when left unanswered

- **Cons**: the dialog would then ask the same thing again on the dashboard, one minute later.

### On, without showing it at setup

- **Cons**: a report nobody was told about. Rejected outright.

## Reasoning

The reports are worth having only if enough installations send them, and the first screen is the one
everybody reads. Asking there, and waiting for an answer, makes sure the question is seen without
answering it for anyone.

## Trade-offs accepted

- One more click to create the account, on an installation that has a collector.
- Fewer reports than with a switch that starts on.
- The machine that receives a report sees the address it comes from, as any server does. The interface
  says that reports do not contain it, and the collector is set up not to keep it.

## Consequences

- `GET /api/setup/status` gains `reportsAvailable`; the two routes that create the first account accept
  `shareReports`. The routes do not require it: the interface does, and a missing answer counts as no
  until the dialog gets one.
- The switch moves from Diagnostics to Space and system in Settings: the desktop app hides Diagnostics
  outside advanced mode, and a choice made on the first screen has to be undone where it says.
- The project hosts a collector, with the settings the promises rely on:
  [Receiving the reports](../features/telemetry.md#receiving-the-reports-maintainers).
