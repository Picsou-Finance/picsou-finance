# ADR: A typed repayment plan belongs to the member, the balance to the bank

> Date: 2027-01-01
> Status: ✅ Active

## Context

A mortgage can start with a deferral and change payment several times. The BPCE home-loan detail
gives one next payment and a few counters, never the steps or the insurance. Without them Picsou
can draw no schedule, and guessing them produced a false insurance and a false balance.

## Decision

The member types the steps (`debt_step`) and where the insurance is paid (`debt.insurance_mode`).
A sync never writes the terms of a debt that has steps. What the bank reports is stored apart
(`debt.bank_*`) and shown as the bank's. A synced loan with steps keeps the bank's balance in every
total; its plan only gives the schedule, the payment and the costs. The schedule is still computed
on read ([2026-04-26](2026-04-26-loan-amortization-on-the-fly.md)).

## Alternatives considered

### Infer the steps from successive next payments

- **Pros**: nothing to type.
- **Cons**: says nothing of the steps to come, and a missed sync hides a past one.

### Merge the plan with the terms of each sync

- **Pros**: the rate and the amount stay current.
- **Cons**: the reported rate is the next payment's, zero during some deferrals. Applied to the
  whole plan, it would change every step.

### Value the loan from the plan, as a level loan from its schedule

- **Pros**: one rule for every loan.
- **Cons**: a typed plan is less certain than the balance the bank states, and would replace it.

## Reasoning

Each figure has one owner, so a sync and an edit cannot undo each other.

## Trade-offs accepted

- The member updates the plan by hand after a renegotiation.
- One rate and one insurance amount for the whole plan.
- A synced level loan keeps its former rule: its schedule gives the balance between syncs.

## Consequences

- `debt.schedule_unavailable` remembers that the stored terms make no schedule by themselves. It
  outlives the plan, so removing one never swaps the bank's balance for an estimate.
- `loans::outstanding` is the only place that chooses between schedule and balance.
- `ledger::liabilities` is the only reader of `debt_step`: it loads every `Debt` with its steps.
