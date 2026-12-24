# Economic model

How the protocol's incentives line up for each participant. Everything here is
derived from the contract's rules (cited by function) and is arithmetic on
stated assumptions. It is analysis, not a forecast, and none of the projected
numbers are measurements.

## Notation

| Symbol | Meaning | Contract field |
| --- | --- | --- |
| `n` | members, which is also the number of cycles | `size` |
| `c` | contribution per member per cycle | `contribution` |
| `d` | flat deposit escrowed at join | `deposit` |
| `f` | protocol fee, fraction of the net pot | `fee_bps / 10_000` (max 10%) |
| `k` | keeper reward, fraction of the cycle's slashes | `keeper_reward_bps / 10_000` (max 5%) |
| `p` | a member's payout position, `1..n` | join order, or the co-signed custom order |
| `T` | seconds per cycle | `period_secs` (min 3600) |

A full circle moves `n·c` into each pot, `n` times, so total throughput is
`n²·c`.

## Roles and payoffs

### Member who always pays

Pays `c` in each of `n` cycles (`n·c`), receives one pot `n·c·(1 − f)` at
position `p`, and gets `d` back at completion. Net cash: `−f·n·c`. What they buy
for that is **timing**. Before their payout they are a net saver (up to `p·c`
paid in and not yet returned); after it they hold an interest-free advance of up
to `(n − p)·c` that they repay through later contributions. Position 1 is a pure
borrower and position `n` a pure saver. A rational member joins when the value
of that timing to them (their own discount rate against the capital locked in
`d`) exceeds `f·n·c` plus transaction costs. Because order is fixed at join (or
changed by a unanimous co-signed re-order, `set_payout_order`, or a two-party
`swap_positions`), positions can be traded off-contract.

### Member who considers defaulting

A member who has already been paid (position `p`) still owes `(n − p)·c`.
Stopping payment has these consequences in the contract:

1. Each missed cycle slashes `min(deposit_remaining, c)` from their deposit, and
   that slash goes **into the pot**, so while the deposit lasts the other
   members are paid in full.
2. Once the remaining deposit cannot cover `c` they become `defaulted`: out of
   the rotation, no refund, reported to `reputation`. From then on the pot is
   short by `c` per cycle.
3. With `max_misses > 0` a member is exited earlier with the unspent deposit
   returned, and the misses are still reported.

So the deposit pays for the first `⌊d / c⌋` missed cycles and the other members
absorb the rest. Define the **uncovered obligation** of a member at position `p`:

```
U(p) = max(0, (n − p)·c − d)
```

`U(p)` is the most that defaulting can cost the *other* members, and it is largest
for the earliest positions: `U(1) = max(0, (n − 1)·c − d)`. For `p = n` it is 0:
the last recipient owes nothing afterwards, so there is nothing to default on.

### Nash equilibrium for defaults

Model one member who has just received their pot, knowing everyone else keeps
paying. Let `R` be the cost to them of a recorded default (reputation, see below),
expressed in the same units.

| Choice | Pays from now on | Keeps | Pays in reputation |
| --- | --- | --- | --- |
| Keep paying | `(n − p)·c` | `d` back at the end | 0 |
| Stop paying | 0 | 0 (the deposit is slashed away) | `R` |

Stopping is better when `(n − p)·c − d > R`. Therefore:

- **Honest play is a best response for position `p`** when `d + R ≥ (n − p)·c`.
  With `R = 0` that means `d ≥ (n − p)·c`, i.e. only the last
  `⌊d/c⌋ + 1` positions are protected by the deposit alone.
- **Early positions are protected only by `R`.** The deposit is deliberately not
  sized to close that gap: full collateral (`d ≥ (n − 1)·c`) would make the
  product pointless (see [Deposits, slashing & default](deposits-and-default.md)).
- **Everyone-pays is a Nash equilibrium** exactly when every position satisfies
  `d + R ≥ (n − p)·c`, that is, for `p = 1`, when `R ≥ (n − 1)·c − d`. If it
  fails for early `p`, the member at that position defaults after being paid, and
  later members absorb `U(p)`. That outcome is also an equilibrium (nobody gains
  by paying alone), which is the usual ROSCA coordination failure.

What shifts it, with the contract mechanisms:

| Lever | Effect on defection |
| --- | --- |
| Larger `d` | Lowers `U(p)` for every `p`; locks more capital up front |
| Smaller `n` or `c` | Lowers `(n − p)·c`, the amount at stake |
| `min_score`, `max_defaults` gates (`join` checks `reputation`) | Make `R` real: a defaulter is refused by circles that gate, so `R` is the value of future access |
| `max_misses` | Exits a member early with the deposit returned; shortens the window in which others subsidise |
| Creator-chosen order, with unanimous co-sign (`set_payout_order`) | Late-position members can ask to be paid late; risk-averse members sort themselves |
| Slash flows into the pot | Defaulting before `d` runs out hurts the defaulter only; harm to others begins at `U(p) > 0` |

Reputation is where the protocol is thinnest: `reputation` stores two counts and
the circle only reads them at `join`, and only if the creator set a gate. A
member in circles with no gate loses nothing but `d` by defaulting, so an
**ungated circle with early positions is exactly the case where `d + R < (n − p)·c`
and the equilibrium above applies.** That is a parameter choice by creators, not
a protocol bug, and it is why `min_score` and `max_defaults` exist.

Sybil resistance bounds `R`: a defaulter can come back as a fresh address with no
history. Whether that costs anything depends on how the `reputation` contract
scores an address with no record against a circle's `min_score`; a gate that a
no-history address cannot pass is what turns a fresh address into a cost, while
`max_defaults` alone does not (a new address has zero defaults).

### Creator

- **Costs:** a flat creation fee if the admin set one (`creation_fee`), the same
  deposit as everyone, and gas. Open-circle count per creator is capped
  (`open_circle_cap`).
- **Powers:** set name/description/gates at creation, invite, cancel or remove
  members while `Open`, `transfer_creator`. **No power over funds:** the creator
  cannot move escrow, change `c`, `d`, `n`, reorder payouts alone (reordering
  needs every active member's signature), or cancel once `Active`.
- **Incentive:** creators earn nothing from the protocol; their gain is the same
  payout timing as any member plus organising their own group. Spam is limited by
  the creation fee and the open-circle cap, not by an economic return.

### Keeper (settlement caller)

`settle_cycle` is permissionless. The keeper is paid
`keeper_reward = slashed_this_cycle × k` from slashes only, never from
contributions, so a keeper earns **only when someone missed**:

```
keeper_reward = slash_this_cycle × keeper_reward_bps / 10 000     (k ≤ 5%)
```

With `k = 5%` and one member slashed `c = 100`, the keeper earns 5 units per
settlement. Whether that covers a transaction depends on the network fee, which
is outside the contract, so a keeper is paid only on defaults and costs a fee on
every settlement. Consequences:

- On-time circles pay keepers nothing, so **liveness of a healthy circle depends
  on someone with their own reason to settle**: the member waiting for their pot
  (they gain `n·c·(1 − f)` by settling), or `auto_settle` firing from the last
  `contribute`.
- The recipient of the *current* cycle has the strongest reason; members
  who have already been paid have none, which is why a settlement can stall late
  in a circle until the next recipient calls it.
- Whether a keeper reward covers a transaction depends on the slash relative to
  the network fee, so larger `c` and `k` make keeping worth doing only when
  members actually default. The cap on `k` (`MAX_KEEPER_REWARD_BPS`, 5%) stops a
  creator from making the reward a reason to *prefer* defaults.
- Self-dealing: a member can be their own keeper, but earns `k·slash` against
  losing the slash, so deliberately missing to farm the reward loses `(1 − k)` of
  every slash.

### Protocol (fee recipient)

Fee revenue per circle (fees are transferred out at each settlement, not held):

```
fee per settlement = (pot − keeper_reward) × f        (f ≤ 10%)
revenue per circle ≈ f × n × (n·c) = f·n²·c           (no defaults)
```

plus the flat `creation_fee` per circle. The protocol earns nothing on deposits,
holds no funds beyond escrow, and cannot withdraw from circles: `withdraw_fees`
only resets a cumulative counter. Revenue therefore scales with **throughput**
`n²·c` and the **number of circles that complete**, not with deposits or TVL
alone.

## Fee sustainability

Illustrative arithmetic only. Inputs are assumptions chosen to show the shape,
not data from any deployment.

Assumptions: `f = 0.5%` (`fee_bps = 50`), `creation_fee = 0`, all circles
complete without default, average circle `n = 10`, `c = 50` units.

| Quantity | Value |
| --- | --- |
| Throughput per circle `n²·c` | 5 000 |
| Fee revenue per circle `f·n²·c` | 25 |
| Cost to a member over a circle `f·n·c` | 2.5 (0.5% of what they receive) |

| Completed circles per year | Fee revenue per year |
| --- | --- |
| 100 | 2 500 |
| 1 000 | 25 000 |
| 10 000 | 250 000 |

Sensitivity: revenue is linear in `f` and in `c`, and **quadratic in `n`** at fixed
`c` (a 20-member circle moves four times the throughput of a 10-member one), but
larger circles also carry larger `(n − p)·c` and so more default risk per the
equilibrium above. At the 10% `MAX_FEE_BPS` cap the same 1 000 circles would
raise 500 000 but cost each member 10% of every pot, which a member compares
against informal circles that charge 0%. Fees are paid by the *recipient's* pot,
so the burden falls on the member who is paid, not evenly by cycle.

Sustainability questions the contract cannot answer, which the operator must:

1. **Costs are off-chain.** Infrastructure, indexing and keeper operation are not
   modelled; break-even volume is `fixed costs / (f·n²·c)` circles per year.
2. **Fees rise and fall with default rate.** A defaulted pot is smaller, so the
   fee shrinks with `(pot − keeper_reward) × f`; and a keeper reward is paid out
   of slashes before the fee is taken.
3. **A fee change affects only later settlements** (`set_fee` takes effect on the
   next settlement), so it can be tuned without migrating circles.
4. **Metrics for tuning:** `settlements`, `active_circles` and `total_locked` from
   the periodic [`metrics` event](../reference/events.md) give the denominator
   (volume) the break-even needs.

## Summary

| Role | Gets | Gives | Aligned when |
| --- | --- | --- | --- |
| Member | Timing of a lump sum; forced saving | `f·n·c` fee, locked deposit | `d + R ≥ (n − p)·c` at their position, else early positions can defect |
| Creator | Same as a member; organising | creation fee, deposit | their gates make `R` real |
| Keeper | `k × slashes` | a transaction fee | slashes are large; otherwise recipients settle for themselves |
| Protocol | `f × throughput` + creation fees | infrastructure | volume exceeds fixed costs |
