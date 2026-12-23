# Formal specification of the circle lifecycle

The circle state machine and its escrow accounting are specified in TLA+ in
[`docs/formal/CircleLifecycle.tla`](../formal/CircleLifecycle.tla), with a TLC
model in [`CircleLifecycle.cfg`](../formal/CircleLifecycle.cfg). This page says
what the spec covers, how each action maps to the contract, what it proves and
what it deliberately leaves out.

> ⚠️ **What was and was not run**
>
> TLC needs a JVM, and the environment this spec was written in has none. The
> `.tla`/`.cfg` pair has **not** been run through TLC, so it may still contain
> syntax or type errors that TLC would report. To close that gap,
> [`docs/formal/check_model.py`](../formal/check_model.py) is a line-by-line Python
> port of the same actions. It enumerates every reachable state of the same
> bounded instance and checks the same invariants and action properties; the
> results are below. Run TLC (`java -jar tla2tools.jar -config CircleLifecycle.cfg
> CircleLifecycle.tla`) before relying on the spec as a TLC-verified artifact.

## Model

One circle, three addresses, `Size = 3`, `Contribution = 2`, `Deposit = 3`. The
deposit is below `Size × Contribution = 6` on purpose: a bond prices default, it
does not fully collateralize (see [Deposits, slashing & default](deposits-and-default.md)).

State: `status`, the join-ordered member sequence `order`, and per address
`dep` (deposit remaining), `received`, `defaulted`, `exited`, `paid`, `misses`,
plus `late` (current cycle's deadline and grace have passed), `joinClosed`,
`bal` (tokens the contract holds for this circle), `carried` (force-skipped
contributions) and `stranded`.

### Actions and the contract functions they model

| Action | Contract function(s) | Enabled when |
| --- | --- | --- |
| `Init` | `create_circle*` | creator joined, deposit escrowed, `Open` |
| `Join(m)` | `join`, `join_circle` | `Open`, before the join deadline, room left; the last join makes it `Active` |
| `Leave(m)` | `leave` (member), `remove_member` (creator) | `Open`, `m` is not the creator |
| `Cancel` | `cancel` | `Open`; every deposit refunded |
| `Expire` | `expire` | `Open` after the join deadline; same effect as `cancel` |
| `JoinDeadlinePasses` | the ledger clock | `Open`, circle has a deadline |
| `Contribute(m)` | `contribute`, `contribute_for` | `Active`, `m` active and unpaid |
| `CycleDeadlinePasses` | the ledger clock | `Active` |
| `Settle` | `settle_cycle`, `settle_if_due` | `Active` and (every active member paid, or the deadline plus grace passed) |
| `ForceSkip` | `force_skip_cycle` | `Active` and before the deadline |

`Settle` follows `settle_due_cycle` step by step: members who did not pay are
slashed `min(deposit, contribution)`; a member whose deposit could not cover the
contribution becomes `defaulted`; one who reaches `MaxMisses` with deposit left
is `exited` with the rest refunded; the first active, unpaid-out member in join
order receives the pot (including any carried pot); when no active member is
still owed a payout the circle becomes `Completed` and active members' deposits
are refunded.

## Properties

Invariants (checked in every reachable state):

| Property | Meaning |
| --- | --- |
| `TypeOK` | variables stay in their domains |
| `Solvent` | `bal = Σ deposits + Contribution × (members paid this cycle) + carried + stranded`: the contract holds exactly what it owes |
| `ClosedHoldsNothing` | a `Completed` or `Cancelled` circle holds only `stranded` |
| `RosterMatchesStatus` | `Open` has fewer than `Size` members; `Active` and `Completed` have exactly `Size` |
| `ActiveOwesSomeone` | an `Active` circle always has an active member who has not been paid, so a settlement always has a recipient or ends the circle |

Action properties (every transition):

| Property | Meaning |
| --- | --- |
| `TerminalIsAbsorbing` | `Completed` and `Cancelled` never change |
| `CancelOnlyFromOpen`, `CompleteOnlyFromActive` | the only edges into each terminal state |
| `NoReopening` | nothing returns to `Open` |
| `ReceivedIsMonotone` | a member who has been paid stays paid, so nobody is paid twice |
| `DefaultIsPermanent` | `defaulted` and `exited` are never cleared |

Liveness, under weak fairness of the two clocks (`CycleDeadlinePasses`,
`JoinDeadlinePasses`) and of `Settle` and `Expire`:

| Property | Meaning |
| --- | --- |
| `ActiveFinishes` | an `Active` circle eventually reaches `Completed` |
| `OpenResolves` | a circle with a join deadline eventually leaves `Open` (activates or is cancelled) |

No fairness is assumed for `Contribute`, `Join` or `Cancel`: members may stay
silent and a creator may never cancel. That is why an `Open` circle with no
deadline is not claimed to resolve, and why `Active` progress comes from the
clock plus a keeper (or any member) calling `settle_cycle`, not from members.

## Results

`python docs/formal/check_model.py` explores the same bounded instance for
`MaxMisses ∈ {0, 1, 2}` and with and without a join deadline:

```
MaxMisses=0 HasDeadline=True: 1652 states, 72 completed, 6 cancelled: all checks pass
MaxMisses=0 HasDeadline=False: 1646 states, 72 completed, 3 cancelled: all checks pass
MaxMisses=1 HasDeadline=True: 496 states, 36 completed, 6 cancelled: all checks pass
MaxMisses=1 HasDeadline=False: 490 states, 36 completed, 3 cancelled: all checks pass
MaxMisses=2 HasDeadline=True: 1652 states, 72 completed, 6 cancelled: all checks pass
MaxMisses=2 HasDeadline=False: 1646 states, 72 completed, 3 cancelled: all checks pass
```

The liveness properties are checked there by a progress argument rather than by
a temporal-logic engine: in every `Active` state `CycleDeadlinePasses` or
`Settle` is enabled, and the graph restricted to `Active` states has no cycle, so
a behaviour that keeps taking enabled fair steps must leave `Active`; the same
argument covers `Open` once `JoinDeadlinePasses` has fired. The script was
sanity-checked by mutation: removing the slash deduction trips `Solvent`, and
letting a `Completed` circle reopen trips the terminal-state check.

## Findings about the contract

- **`stranded`.** The contract's own comment in `settle_due_cycle` notes that a
  pot carried over from a force-skipped cycle, when every remaining member then
  misses with no deposit left to slash, has nobody to be returned to and stays in
  the contract. The spec carries this as `stranded` instead of hiding it, and
  `ClosedHoldsNothing` is stated as `bal = stranded`. At the bounds checked here
  the state is not reachable (it needs more cycles than three members allow), so
  `stranded` stays 0; with larger instances TLC may reach it.
- **The clock is the only liveness source.** An `Active` circle in which nobody
  contributes still completes, because the deadline passes and a settlement
  slashes and defaults the silent members. Someone must call `settle_cycle`:
  nothing in the contract does it by itself unless `auto_settle` fires from a
  `contribute`.

## Not modelled

- Token amounts beyond the small constants, the protocol fee and the keeper
  reward (both only move value out of the pot), prepaid contributions
  (`prepay_contribution`), and the `reputation` contract.
- `set_payout_order` and `swap_positions`, which permute `order` without changing
  status or balances.
- `transfer_creator`, `update_circle_metadata`, invites, the pause flag and token
  allow-list (they gate who may act, not the status machine).
- Several circles at once: circles share only counters and configuration, and
  settlements are guarded per circle against re-entrancy.
- Real time: the clock is two flags.

## Keeping the spec honest

The status machine changes rarely, but the spec should move with it. A change to
`settle_due_cycle`, `force_skip_cycle`, `join`, `leave`, `remove_member`,
`cancel` or `expire` should be mirrored in `CircleLifecycle.tla` and
`check_model.py` in the same PR.
