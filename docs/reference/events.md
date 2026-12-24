# Events

Both contracts publish events on every state change. These are consumed by the
app repo's indexer, and their shapes are a **compatibility contract** between the
two repositories.

> ⚠️ **Note**
>
> Changing a topic pair or a data tuple silently breaks every consumer — the
> indexer's decoder returns `null` for a shape it does not recognise rather than
> erroring. Any such change requires coordinated issues in both repos, and the
> contract change must ship and deploy first. The source carries this warning too.

Every event uses a two-symbol topic: a namespace and a name.

## How they are defined

Each event is a `#[contractevent]` struct in the contract's `events.rs` with both
topics fixed (`topics = ["circle", "join"]`) and `data_format` set to `vec` (the
fields, in declaration order) or `single-value` (the one field on its own). This
reproduces, byte for byte, what the deprecated `Events::publish` emitted, so the
migration (#12) is not a breaking change: no redeploy, indexer change or
`openajo-app` release is needed. `test_events.rs` in each contract pins the
topics and data of every event.

Do not use `data_format = "map"` (the macro's default) or reorder fields: either
changes the wire format.

## `circle` events

Topic namespace: `circle`.

| Name | Data tuple | Emitted when |
| --- | --- | --- |
| `init` | `(admin: Address, reputation: Address)` | The contract is initialized |
| `create` | `(id: u32, creator: Address)` | A circle is created |
| `join` | `(id: u32, member: Address)` | A member joins |
| `leave` | `(id: u32, member: Address)` | A member leaves an open circle and takes the deposit back. A sole creator leaving cancels the circle instead and emits `cancel` |
| `remove` | `(id: u32, member: Address)` | The creator removes a member from an open circle |
| `start` | `id: u32` | The circle activates (fills to `size`) |
| `metrics` | `(token: Address, active_circles: u32, total_circles: u32, settlements: u64, total_locked: i128)` | Every `metrics_interval`-th settlement, when the admin has set an interval (#345); see below |
| `circle_activated` | `(id: u32, started_at: u64, member_count: u32)` | The circle transitions `Open` → `Active` when the last member joins (#233); `started_at` is the effective start (`max(join timestamp, start_at)`) and `member_count` equals the circle's `size`. Emitted alongside `start`, which is retained for existing consumers |
| `contrib` | `(id: u32, member: Address, cycle: u32)` | A member contributes (also emitted for the credited member of a `contribute_for`) |
| `bonus` | `(id: u32, member: Address, amount: i128, cycle: u32)` | An early contribution earns a token-pool bonus (#359) |
| `invite` | `(id: u32, creator: Address, member: Address)` | The creator invites an address to an invite-only circle (#38) |
| `contrib_for` | `(id: u32, payer: Address, member: Address, cycle: u32)` | A sponsor paid a member's contribution via `contribute_for` (#40) |
| `anchor_set` | `(anchor: Address, allowed: bool)` | The admin allowed or removed an anchor (#341) |
| `anchor_open` | `(id: u32, anchor: Address, member: Address, deposit_ref: BytesN<32>, expires_at: u64)` | An anchor opened a pending deposit for a member (#341) |
| `anchor_conf` | `(id: u32, anchor: Address, member: Address, deposit_ref: BytesN<32>, amount: i128)` | The anchor confirmed a deposit and the member was credited; `contrib` and `contrib_for` are emitted too (#341) |
| `anchor_exp` | `(id: u32, anchor: Address, member: Address, deposit_ref: BytesN<32>)` | A pending deposit passed its timeout and was expired (#341) |
| `received` | `(id: u32, token: Address, from: Address, member: Address, amount: i128)` | `receive_transfer` matched an incoming transfer to a circle and credited it; `contrib` is emitted too (#342) |
| `prepaid` | `(id: u32, member: Address, cycles: u32, amount: i128)` | A member prepaid contributions for `cycles` cycles, escrowing `amount` (#41) |
| `prepaid_refunded` | `(id: u32, member: Address, amount: i128)` | Unused prepaid cycles were refunded because the circle completed early (#41) |
| `slash` | `(id: u32, member: Address, amount: i128)` | A deposit is slashed to cover a miss |
| `default` | `(id: u32, member: Address)` | A member's bond ran short and they defaulted |
| `report_failed` | `(id: u32, member: Address, was_default: bool)` | A reputation report did not go through; funds moved regardless (#20) |
| `exited` | `(id: u32, member: Address, refund: i128)` | `settle_cycle` exited a member who reached the circle's `max_misses`, returning `refund` of their deposit |
| `payout` | `(id: u32, recipient: Address, amount: i128, cycle: u32, fee: i128)` | The pot is paid out |
| `complete` | `id: u32` | The circle completes |
| `recurred` | `(previous_id: u32, new_id: u32)` | A completed recurring circle creates its successor |
| `renewal_optout` | `(id: u32, member: Address)` | A member opts out of the next renewal |
| `cancel` | `id: u32` | An open circle is cancelled |
| `expire` | `id: u32` | An unfilled circle is expired after its join deadline; the cancel events follow (#35) |
| `creator` | `(id: u32, from: Address, to: Address)` | The creator role of an open circle is transferred (#36) |
| `paused` | `paused: bool` | The admin pauses or unpauses new funds (#34) |
| `upgrade` | `new_wasm_hash: BytesN<32>` | The admin replaces the contract Wasm |
| `propose_admin` | `new_admin: Address` | The admin proposes a new admin |
| `accept_admin` | `new_admin: Address` | The proposed admin accepts the transfer |

### The `metrics` event (#345)

Off by default. The admin sets `set_metrics_interval(n)`; from then on every
`n`-th settled cycle (counted across all circles) publishes one `metrics` event
for the settled circle's token. `0` turns it off again.

| Field | Meaning |
| --- | --- |
| `token` | Token of the circle whose settlement triggered the event |
| `active_circles` | Circles currently `Active`, across all tokens |
| `total_circles` | Circles ever created |
| `settlements` | Settlements processed since deployment (force-skipped cycles are not counted) |
| `total_locked` | The contract's balance of `token` at that moment: all escrow in that token |

An indexer builds a time series keyed by `(token, settlements)`. `total_locked`
is read from the token, so tokens sent to the contract directly are counted too.
`active_circles` and `settlements` count from the version that introduces them, so
a contract upgraded with circles already running under-counts those until they
finish. The same counters are readable at any time with `get_metrics()`.

Note that `start`, `complete`, and `cancel` publish a bare `u32`, not a tuple —
they carry only the circle id. The others publish tuples.

## `reputation` events

Topic namespace: `rep`.

| Name | Data tuple | Emitted when |
| --- | --- | --- |
| `init` | `admin: Address` (bare value) | The contract is initialized |
| `complete` | `(member: Address, context: u64)` | A completion is recorded |
| `default` | `(member: Address, context: u64)` | A default is recorded |
| `tiers` | `(silver: u32, gold: u32)` | The admin changes reputation tier thresholds |
| `tier` | `(member: Address, previous: ReputationTier, current: ReputationTier, score: u32)` | A member's reputation tier changes |
| `correct` | `(member, before, after, reason_hash)` | The admin corrects a record |
| `upgrade` | `new_wasm_hash: BytesN<32>` | The admin replaces the contract Wasm |
| `propose_admin` | `new_admin: Address` | The admin proposes a new admin |
| `accept_admin` | `new_admin: Address` | The proposed admin accepts the transfer |

`context` is the reporting circle's id (`0` when a reporter has no circle
context). It lets the indexer attribute an outcome to a circle without changing
the member's aggregate counters.

## How the indexer uses them

The indexer does **not** treat these events as the source of truth for state. It
uses them only as a signal for *which* circles changed, then re-reads those
circles from the contract by simulation. So the important thing about an event is
its identity and which circle it names — not any running total you might try to
derive from the data field. A missed event costs the indexer a timeline entry,
never a wrong balance. See the
[indexer documentation](https://github.com/OGRoute/openajo-app/blob/main/docs/architecture/indexer.md).

## Slash and payout amounts

`slash.amount` and `payout.amount` are `i128` raw token units, like every other
amount in the system. A consumer should format them with the token's decimals (7
for the SACs used here) only at display time.
