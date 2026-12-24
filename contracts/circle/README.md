# `circle`

The savings circle (ajo / esusu / adashe) contract. One deployed instance runs
many circles and holds all of their funds.

Each member of a circle escrows a deposit, then pays a fixed contribution every
cycle. Each cycle, one member receives the whole pot, until everyone has had a
turn. A missed contribution is taken from the member's deposit. A member whose
deposit cannot cover a miss is marked defaulted, skipped in the rotation and
reported to the [`reputation`](../reputation/README.md) contract.
As members join an open circle, the contract records their co-membership links
and shared-circle counts in the reputation contract's social graph.

A circle moves through these states:

```text
Open ──(last member joins)──> Active ──(every active member paid out)──> Completed
  └──(creator cancels)──> Cancelled
```

## Source layout

| File | Contents |
| --- | --- |
| [`src/lib.rs`](src/lib.rs) | Entry points, and the deposit and slash accounting with a worked example |
| [`src/settlement.rs`](src/settlement.rs) | The `settle_cycle` algorithm |
| [`src/storage.rs`](src/storage.rs) | Storage keys (`DataKey`) and read/write helpers |
| [`src/types.rs`](src/types.rs) | Stored and returned data types |
| [`src/validation.rs`](src/validation.rs) | Argument and state checks |
| [`src/events.rs`](src/events.rs) | Event emitters |
| [`src/errors.rs`](src/errors.rs) | Error codes, each with the functions that raise it |

## Entry points

Amounts are `i128` in raw token units. Times are Unix seconds. Rates are in
basis points (`100` = 1 %). "Auth" is the address that must sign.

### Setup and admin

#### `__constructor(admin, reputation)`

Sets up the instance. Runs once, inside the deployment transaction.

| Parameter | Type | Description |
| --- | --- | --- |
| `admin` | `Address` | May change admin settings (open-circle cap, protocol fee), transfer admin and upgrade the contract; also the initial fee recipient |
| `reputation` | `Address` | The `reputation` contract that outcomes are reported to; the zero address reverts `BadParams` (#234), since settlement reports to it |

#### `propose_admin(admin, new_admin)`

Starts a two-step admin handover. Auth: `admin`, which must be the stored admin.
Stores `new_admin` as the pending admin and emits `propose_admin`. The stored
admin does not change until `new_admin` accepts.

| Parameter | Type | Description |
| --- | --- | --- |
| `admin` | `Address` | Must be and sign as the stored admin |
| `new_admin` | `Address` | Proposed next admin |

#### `accept_admin(new_admin)`

Completes a handover. Auth: `new_admin`, which must match the pending proposal
(else `NotPendingAdmin`). Updates `config.admin`, clears the pending entry and
emits `accept_admin`.

| Parameter | Type | Description |
| --- | --- | --- |
| `new_admin` | `Address` | The proposed admin, signing to accept |

#### `upgrade(admin, new_wasm_hash)`

Replaces the contract's Wasm in place. Auth: `admin`, which must be the stored
admin (else `NotAdmin`). The hash must already be uploaded. Emits `upgrade` with
the hash. Storage and escrowed funds stay in place. See
[upgrades](../../docs/design/upgrades.md).

| Parameter | Type | Description |
| --- | --- | --- |
| `admin` | `Address` | Must be and sign as the stored admin |
| `new_wasm_hash` | `BytesN<32>` | Hash of the uploaded replacement Wasm |

#### `set_open_circle_cap(cap)`

Limits how many `Open` circles one creator may have. Auth: the stored admin.

| Parameter | Type | Description |
| --- | --- | --- |
| `cap` | `u32` | Maximum `Open` circles per creator; `u32::MAX` (the default) means no limit |

#### `set_fee(fee_bps, fee_recipient)`

Sets the protocol fee taken from each payout. Applies to existing circles too.
Auth: the stored admin.

| Parameter | Type | Description |
| --- | --- | --- |
| `fee_bps` | `u32` | Fee rate, at most `MAX_FEE_BPS` (`1_000`, 10 %); `0` (the default) disables it |
| `fee_recipient` | `Address` | Receives the fee |

### Early bonus funding

`fund_bonus_pool(token, funder, amount)` adds a positive amount to the shared
pool for that token; `funder` must authorize the transfer. A protocol treasury
can fund the same pool. `withdraw_bonus_pool(token, recipient, amount)` lets
the admin recover unused pool funds. An eligible contribution made strictly
before the configured cutoff pays the bonus to the credited member; prepayments
do not earn a bonus.

### Circle templates

The admin manages persistent templates with `create_template(name, params)`,
`update_template(template_id, name, params)`, and
`delete_template(template_id)`. Names must be non-empty valid UTF-8 of at most
64 bytes, and the circle parameters are validated before storage. Anyone can
inspect a single template with `get_template` or list templates with
`get_templates(start, limit)`. A creator can call
`create_circle_from_template(creator, template_id)` to create a circle from the
stored `CircleParams`; ordinary creation validation and creator authorization
still apply.

### Creating a circle

Each creation function escrows the creator's deposit, adds the creator as the
first member and returns the new circle's `u32` id. Auth: `creator`.

#### `create_circle(creator, token, contribution, deposit, size, period_secs, meta, start_at, auto_settle, randomize_order, keeper_reward_bps) -> u32`

| Parameter | Type | Description |
| --- | --- | --- |
| `creator` | `Address` | Creates the circle and becomes its first member |
| `token` | `Address` | Token contract the circle uses for all payments |
| `contribution` | `i128` | Amount each member pays per cycle; at least `1` |
| `deposit` | `i128` | Amount each member escrows on joining; `0` or more |
| `size` | `u32` | Number of members needed to start; at least `2` |
| `period_secs` | `u64` | Length of a cycle; `MIN_PERIOD_SECS` (`3600`) to `MAX_PERIOD_SECS` (365 days) |
| `meta` | `Option<BytesN<32>>` | Optional hash of off-chain metadata; cannot be changed later |
| `start_at` | `u64` | Earliest start time; `0` starts the circle as soon as it fills |
| `auto_settle` | `bool` | Settle inside `contribute` once every active member has paid |
| `randomize_order` | `bool` | Shuffle the payout order when the circle fills |
| `keeper_reward_bps` | `u32` | Share of each cycle's slashes paid to the `keeper` passed to `settle_cycle`; `0` disables it |

#### `create_circle_with_grace(creator, token, contribution, deposit, size, period_secs, grace_secs, meta, start_at, auto_settle, randomize_order, keeper_reward_bps) -> u32`

The same as `create_circle`, plus:

| Parameter | Type | Description |
| --- | --- | --- |
| `grace_secs` | `u64` | Extra time after the deadline before a cycle with missing contributions can settle |

#### `create_circle_with_params(creator, params) -> u32`

A short form. Every setting that is not in `params` is zero, off or unset.

| Parameter | Type | Description |
| --- | --- | --- |
| `creator` | `Address` | Creates the circle and becomes its first member |
| `params` | `CircleParams` | `token`, `contribution`, `deposit`, `size` and `period_secs`, as above, plus `max_misses`, `min_score`, `slash_bps` and `post_payout_lock_secs` |

`CircleParams` is where new circle settings live, so it is the only way to set
`slash_bps` (the fraction of a missed contribution taken from the deposit, in
basis points; `10_000` = all of it, which is what the other constructors use)
and `post_payout_lock_secs` (how long after being paid a member must stay
before they may `leave`; `0` = no lock).

#### `create_circle_from_template(creator, template_id) -> u32`

Creates a circle from a stored template's `CircleParams`. The creator still
authorizes and funds the usual deposit, and creation-time checks still apply.

#### `create_circle_with_schedule(creator, params, schedule) -> u32`

Creates a circle from `CircleParams`, replacing `params.period_secs` with a
named schedule. `schedule` is `Weekly` (604,800 seconds), `Biweekly`
(1,209,600), `Monthly` (2,592,000), or `Custom(period_secs)`. Existing
creation entry points continue to accept raw `period_secs`.

#### `create_circle_with_escalation(creator, params, schedule) -> u32`

Creates a circle with a slash schedule for missed contributions. `schedule`
contains `base_bps`, `step_bps`, and `cap_bps`: the first consecutive miss uses
the base fraction of the contribution, and each following miss increases it
by the step up to the cap. A successful current-cycle contribution resets the
member's streak. Valid rates satisfy `0 < base_bps <= cap_bps <= 10,000` and
`step_bps > 0`. Circles created by existing entry points keep the existing
full-contribution slash behavior.

`get_penalty_escalation(circle_id)` returns the optional configured schedule.

#### `create_circle_with_recurrence(creator, params) -> u32`

Creates a circle from `RecurringCircleParams`, which wraps `CircleParams` and
adds `grace_secs`, `meta`, `start_at`, `auto_settle`, `randomize_order`,
`keeper_reward_bps` and `auto_renew`. When `auto_renew` is true, a completed
circle creates an active successor for members who did not opt out. Deposits
are reused only when at least two members remain and each has their full
configured deposit; otherwise completion proceeds normally and remaining
deposits are refunded. Existing creation entry points continue to set
`auto_renew` to false.

### While a circle is `Open`

| Function | Auth | Parameters | What it does |
| --- | --- | --- | --- |
| `join(circle_id, member)` | `member` | `circle_id: u32`: circle to join<br>`member: Address`: joining address | Escrows the deposit and adds the member. The last member to join starts the circle |
| `opt_out_of_renewal(circle_id, member)` | `member` | `circle_id: u32`: the recurring circle<br>`member: Address`: opting-out member | Permanently opts out of its next renewal; callable while Active |
| `invite(circle_id, creator, member)` | `creator` | `circle_id: u32`: circle<br>`creator: Address`: its creator<br>`member: Address`: invited address | Adds the member to the creator-managed allow-list of an invite-only circle (#38); consumed when they join |
| `set_early_bonus(circle_id, creator, deadline_percent, bonus_bps)` | `creator` | `deadline_percent: u32`: cutoff within each cycle (1–100)<br>`bonus_bps: u32`: fraction of contribution paid as bonus (1–10,000) | Configures a bonus window while the circle is Open; eligible `contribute`/`contribute_for` calls pay the credited member from the shared token pool (#359) |
| `leave(circle_id, member)` | `member` | `circle_id: u32`: circle to leave<br>`member: Address`: leaving member, not the creator | Refunds the deposit and removes the member |
| `remove_member(circle_id, creator, member)` | `creator` | `circle_id: u32`: the circle<br>`creator: Address`: its creator<br>`member: Address`: member to remove, not the creator | Refunds the deposit and removes the member |
| `cancel(circle_id, creator)` | `creator` | `circle_id: u32`: circle to cancel<br>`creator: Address`: its creator | Refunds every deposit and closes the circle |

### While a circle is `Active`

| Function | Auth | Parameters | What it does |
| --- | --- | --- | --- |
| `leave(circle_id, member)` | `member` | `circle_id: u32`: the circle<br>`member: Address`: a member who has already been paid, not the creator | Marks the member `exited` and returns what is left of their deposit, once `post_payout_lock_secs` has elapsed since their payout. Reverts `BadStatus` inside the lock window, and for any member still owed a payout |
| `contribute(circle_id, member)` | `member` | `circle_id: u32`: the circle<br>`member: Address`: paying member | Pays the member's contribution for the current cycle |
| `contribute_for(circle_id, payer, member)` | `payer` | `circle_id: u32`: the circle<br>`payer: Address`: sponsor who funds it<br>`member: Address`: member credited as paid | Pays a member's contribution on their behalf (#40); the member need not sign |
| `prepay_contribution(circle_id, member, cycles)` | `member` | `circle_id: u32`: the circle<br>`member: Address`: prepaying member<br>`cycles: u32`: cycles to fund from the earliest unpaid one | Escrows several cycles up front (#41); applied automatically per cycle, refunded if the circle ends early |
| `settle_cycle(circle_id, keeper)` | none | `circle_id: u32`: circle to settle<br>`keeper: Address`: receives the keeper reward, if any | Slashes missed contributions, pays the pot, then starts the next cycle or completes the circle. Callable once everyone has paid, or after the deadline plus `grace_secs` |
| `set_payout_order(circle_id, creator, order)` | `creator` and every member who has not defaulted | `circle_id: u32`: the circle<br>`creator: Address`: its creator<br>`order: Vec<Address>`: every member exactly once | Replaces the payout order. Only before the first cycle settles |

`swap_positions(circle_id, a, b)` works in both states. It swaps the places of
members `a` and `b` (`Address`) in circle `circle_id` (`u32`). Both must sign,
and neither may have received the pot or defaulted.

### Views

Anyone can call these. `circle_id` is a `u32` and `member` an `Address`.

| Function | Returns |
| --- | --- |
| `get_bonus_pool(token) -> i128` | Available bonus funds for the token |
| `get_early_bonus(circle_id) -> Option<EarlyBonus>` | The circle's configured early window and rate |
| `get_template(template_id) -> CircleTemplate` | A named reusable parameter set; raises `NotFound` for a missing or deleted template |
| `get_templates(start, limit) -> Vec<(u32, CircleTemplate)>` | Up to `MAX_PAGE_SIZE` template records, skipping deleted ids |
| `total_templates() -> u32` | Number of templates ever created |
| `get_circle(circle_id) -> Circle` | The circle's settings and state |
| `get_circles(start, limit) -> Vec<(u32, Circle)>` | Circles with ids from `start: u32`, at most `limit: u32` and never more than `MAX_PAGE_SIZE` (`50`). Ids are dense and cancelled circles stay in the page (status `Cancelled`), so a short page means the id range is exhausted (#236) |
| `get_circles_paged(start, limit) -> (Vec<(u32, Circle)>, bool)` | As `get_circles`, plus `has_more`: whether more circle ids exist beyond the returned page (#236) |
| `get_deposit_remaining(circle_id, member) -> i128` | The member's remaining escrowed deposit (`MemberState::deposit_remaining`); `0` for an unknown circle or member. Read-only, does not extend TTL (#235) |
| `total_circles() -> u32` | Number of circles ever created; ids run from `0` |
| `get_members(circle_id) -> Vec<Address>` | Members in default payout order |
| `get_member(circle_id, member) -> MemberState` | Remaining deposit, and whether the member has received the pot or defaulted |
| `is_member(circle_id, member) -> bool` | Whether the address is in the circle |
| `is_invited(circle_id, member) -> bool` | Whether the address holds an unused creator invitation (#38) |
| `get_prepaid_cycles(circle_id, member) -> u32` | Future cycles the member has prepaid (#41) |
| `has_paid(circle_id, member) -> bool` | Whether the member has paid for the current cycle |
| `get_unpaid(circle_id) -> Vec<Address>` | Active members who have not paid for the current cycle |
| `payout_position(circle_id, member) -> u32` | The member's 0-based place in the default order, not counting defaulted members |
| `next_recipient(circle_id) -> Option<Address>` | The next member to be paid in the default order |
| `cycle_deadline(circle_id) -> u64` | When the current cycle ends, without the grace period |
| `is_due(circle_id) -> bool` | Whether everyone has paid or the deadline has passed, without the grace period |
| `pot_preview(circle_id) -> i128` | The pot if the cycle settled now, before the fee and keeper reward |
| `get_config() -> GlobalConfig` | Admin, reputation contract, open-circle cap and fee settings |
| `version() -> String` | The crate version of this build |

## Storage layout

Keys are the variants of `DataKey` in [`src/storage.rs`](src/storage.rs).

| Key | Storage | Value | Purpose |
| --- | --- | --- | --- |
| `Config` | instance | `GlobalConfig` | Admin, reputation contract, open-circle cap and fee |
| `Count` | instance | `u32` | Circles ever created; also the next id |
| `Circle(id)` | persistent | `Circle` | One circle's settings and state |
| `Members(id)` | persistent | `Vec<Address>` | Members in default payout order |
| `Member(id, address)` | persistent | `MemberState` | One member's remaining deposit and status |
| `OpenCircles(address)` | persistent | `u32` | How many `Open` circles a creator has |
| `PayoutOrder(id)` | persistent | `Vec<Address>` | Custom payout order, only if one was set |
| `Paid(id, cycle, address)` | persistent | `bool` | The member paid for that cycle; removed when it settles |
| `Invited(id, address)` | persistent | `bool` | The creator invited this address to the invite-only circle (#38); removed when they join |
| `EarlyBonus(id)` | persistent | `EarlyBonus` | Optional early-contribution reward configuration (#359) |
| `BonusPool(token)` | persistent | `i128` | Available shared bonus funds for the token (#359) |
| `PenaltyEscalation(id)` | persistent | `PenaltyEscalation` | Optional repeat-miss slash schedule (#358) |
| `DefaultStreak(id, address)` | persistent | `u32` | Consecutive missed contributions for that member (#358) |
| `TemplateCount` | instance | `u32` | Number of circle templates ever created (#360) |
| `Template(id)` | persistent | `CircleTemplate` | Admin-managed named circle parameters (#360) |
| `RenewalOptOut(id, address)` | persistent | `bool` | Member opted out of the circle's next renewal |

Writing a persistent entry extends its lifetime to about 30 days once less than
about 15 days remain. A `Paid` flag instead lives until its cycle deadline plus
grace plus about 30 days (capped at the network maximum), derived from
`period_secs`.

`is_auto_renewing(circle_id)` reports whether a successor is configured, and
`renewal_parent(circle_id)` identifies the completed circle that created it.

## Events

Topics are `("circle", <name>)`. The app's indexer decodes these shapes, so
changing one is a breaking change.

| Name | Data | Emitted when |
| --- | --- | --- |
| `init` | `(admin, reputation)` | The contract is initialized |
| `create` | `(id, creator)` | A circle is created |
| `join` | `(id, member)` | A member joins |
| `remove` | `(id, member)` | The creator removes a member |
| `start` | `id` | The last member joins and the circle becomes `Active` |
| `circle_activated` | `(id, started_at, member_count)` | The circle transitions `Open` → `Active` (#233); `started_at` is the effective start time and `member_count` equals the circle's `size` |
| `cancel` | `id` | The creator cancels the circle |
| `contrib` | `(id, member, cycle)` | A member pays for a cycle |
| `bonus` | `(id, member, amount, cycle)` | An early contribution earns a bonus from the token pool (#359) |
| `invite` | `(id, creator, member)` | The creator invites an address to an invite-only circle (#38) |
| `contrib_for` | `(id, payer, member, cycle)` | A sponsor paid a member's contribution via `contribute_for` (#40) |
| `prepaid` | `(id, member, cycles, amount)` | A member prepaid contributions for several cycles (#41) |
| `prepaid_refunded` | `(id, member, amount)` | Unused prepaid cycles refunded on early completion (#41) |
| `slash` | `(id, member, amount)` | A missed contribution is taken from a deposit |
| `default` | `(id, member)` | A deposit could not cover a miss |
| `keeperrew` | `(id, keeper, amount)` | A keeper reward is paid |
| `payout` | `(id, recipient, amount, cycle, fee)` | The pot is paid; `amount` is what the recipient received |
| `settle` | `(id, cycle, payers, slashed, recipient)` | A cycle settles; `recipient` is empty if nobody was left to pay |
| `complete` | `id` | The circle completes |
| `recurred` | `(previous_id, new_id)` | A completed recurring circle creates its successor |
| `renewal_optout` | `(id, member)` | A member opts out of the next renewal |
| `orderset` | `id` | A custom payout order is set |
| `swappos` | `(id, a, b)` | Two members swap places |
| `upgrade` | `new_wasm_hash` | The admin replaces the contract Wasm |
| `propose_admin` | `new_admin` | The admin proposes a new admin |
| `accept_admin` | `new_admin` | The proposed admin accepts the transfer |

## Known limitations

The contract is unaudited and deployed to testnet only. See
[SECURITY.md](../../SECURITY.md).

- **Deposits do not cover everything a member could owe.** This is deliberate;
  see [Deposits, slashing & default](../../docs/design/deposits-and-default.md).
  After a default, later pots are smaller.
- **`size` has no upper limit.** Settlement reads every member several times, so
  a very large circle could exceed the network's resource limits
  ([#231](https://github.com/OGRoute/openajo-contract/issues/231)).
- **`keeper_reward_bps` has no upper limit.** Above `10_000`, the reward is
  larger than the slashes it is meant to come from
  ([#218](https://github.com/OGRoute/openajo-contract/issues/218)).
- **Some views ignore a custom payout order.** `next_recipient`,
  `payout_position` and `get_members` use the default order. After
  `set_payout_order`, `swap_positions` no longer affects who is paid next.
- **`is_due` ignores the grace period.** It can return `true` while
  `settle_cycle` still fails with `NotDue`.
- **`randomize_order` is only pseudo-random.** Do not rely on it where someone
  could gain by influencing the order
  ([#271](https://github.com/OGRoute/openajo-contract/issues/271)).
- **Some changes emit no event:** `leave`
  ([#25](https://github.com/OGRoute/openajo-contract/issues/25)), deposit
  refunds ([#26](https://github.com/OGRoute/openajo-contract/issues/26)),
  `set_fee` and `set_open_circle_cap`.
- **There is no pause function**
  ([#34](https://github.com/OGRoute/openajo-contract/issues/34)).
  Admin transfer and upgrades are available; see
  [Upgrades and admin transfer](../../docs/design/upgrades.md).
- **Set up at deployment.** The constructor takes the admin, so deploy with the
  right arguments and check the `init` event.

## Development

```bash
cargo test -p circle
stellar contract build
```

See [CONTRIBUTING.md](../../CONTRIBUTING.md) for the checks a change must pass.
