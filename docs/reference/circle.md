# `circle`

The lifecycle contract. One instance manages many circles, each a `u32` id.

Every function that moves funds or changes state requires `require_auth()` from
the acting address, except `settle_cycle` and `settle_if_due`, which are
permissionless by design.

## Admin

### `__constructor(admin, reputation)`

Runs once, inside the deployment transaction. Stores the admin address and the
`reputation` contract id this instance reports to, and emits a `circle`/`init`
event with both. Nobody else can set them, and there is no uninitialized state.
A zero `reputation` address (contract or account form) reverts with `BadParams`
(#234): settlement reports outcomes to that contract, so storing a zero address
would only fail mid-settlement.

See [Deploy to testnet](../building/deploy.md).

### `set_metrics_interval(interval: u32)` and `get_metrics() -> Metrics` (#345)

Admin only (`set_metrics_interval`): publish a `metrics` event every `interval`
settlements; `0` (the default) publishes none. `get_metrics` is a free read of
`{ active_circles, total_circles, settlements, interval }`. See
[Events](events.md#the-metrics-event-345).

### `set_open_circle_cap(cap)`, `set_fee(fee_bps, fee_recipient)`, `set_min_contribution(amount)`

Admin-only setters. Each requires `config.admin` auth and takes effect on new
circles and future settlements. `set_fee` reverts `FeeTooHigh` above
`MAX_FEE_BPS`; `set_min_contribution` reverts `BadParams` for a negative amount.

### `propose_admin(admin, new_admin)`

Admin only: starts a two-step handover. Requires `admin` auth and
`admin == config.admin`, else `NotAdmin`. Stores `new_admin` in the pending-admin
slot and emits `propose_admin` with `new_admin`. The stored admin does not change
until acceptance.

### `accept_admin(new_admin)`

Proposed admin only: completes the handover. Requires `new_admin` auth; reverts
`NotPendingAdmin` if there is no pending proposal or the caller is not the
proposed address. Sets `config.admin = new_admin`, clears the pending entry and
emits `accept_admin` with `new_admin`.

### `upgrade(admin, new_wasm_hash)`

Admin only: replaces this contract's Wasm in place without moving escrowed
funds. Requires `admin` auth and `admin == config.admin`, else `NotAdmin`. The
hash must already be uploaded. Emits `upgrade` with `new_wasm_hash` and applies
the new code when the call succeeds. See [upgrades](../design/upgrades.md) for
the policy and operator procedure.

### `set_paused(paused: bool)` and `is_paused() -> bool` (#34)

Admin-only emergency stop for new funds. While paused, `create_circle*`,
`join`, `join_circle`, `contribute`, `contribute_for` and
`prepay_contribution` revert with `Paused`. `leave`, `remove_member`,
`cancel`, `expire`, `settle_cycle` and `settle_if_due` are never blocked, so
members can always get out and due cycles still settle. Emits `paused`.

> ⚠️ **A pause does not stop the clock.** A cycle whose deadline (plus grace)
> passes while paused settles as usual, and members who could not contribute are
> slashed. Unpause before the affected deadlines, or tell members what to expect.

## Creating and joining

### `create_circle(creator, params: CircleParams) -> u32`

Creates an `Open` circle, adds the creator as member 0, and escrows the creator's
deposit in the same transaction. Uses a zero-second grace period and returns the
new circle id.

### `create_circle_with_grace(creator, token, contribution, deposit, size, period_secs, grace_secs) -> u32`

Creates a circle as above, with a per-circle grace period in seconds. Unpaid
members cannot be slashed until the ledger timestamp is strictly later than
`cycle_deadline + grace_secs`. Fully paid cycles may still settle immediately.
Members may contribute during the grace period until settlement occurs.

`CircleParams` is a struct of `token`, `contribution`, `deposit`, `size`,
`period_secs`, `max_misses`, `min_score`, `max_defaults`, `name`, `description` and
`invite_only`, so new circle settings can be added without growing the argument
list; `create_circle_with_params(creator, params)` takes it. Requires `creator`
auth. Reverts `BadParams` unless:

| Parameter | Rule |
| --- | --- |
| `contribution` | `> 0` and `>= config.min_contribution` (see `set_min_contribution`), raw token units |
| `deposit` | `>= 0` (may be `0`; see [deposits](../design/deposits-and-default.md)) |
| `size` | `>= 2` and `<= MAX_CIRCLE_SIZE` (`500`) |
| `period_secs` | `MIN_PERIOD_SECS` (`3600`, one hour) to `MAX_PERIOD_SECS` (365 days) |
| `grace_secs` | Any `u64` value for `create_circle_with_grace`; `0` for `create_circle` |
| `max_misses` | Any `u32`; `0` (no limit) except through `create_circle_with_params` |
| `min_score` | `None` = no reputation-score gate; otherwise the joiner's `reputation.get_score` must be at least this |
| `max_defaults` | `None` = no defaults gate; otherwise the joiner's recorded defaults must not exceed this (`Some(0)` refuses any prior default), checked via `reputation.get_reputation` at join |
| `name` | UTF-8 bytes, at most 64 bytes |
| `description` | Optional UTF-8 bytes, at most 256 bytes |
| `invite_only` | `true` requires the creator to set an invite hash before other members join |

`token` is the SAC address of the asset the circle runs in.
The older `create_circle` and `create_circle_with_grace` entry points use an
empty name, no description and `invite_only = false`.

### `create_circle_with_recurrence(creator, params: RecurringCircleParams) -> u32`

Creates a circle with the same base `CircleParams` plus `grace_secs`, `meta`,
`start_at`, `auto_settle`, `randomize_order`, `keeper_reward_bps` and
`auto_renew`. When enabled, completion automatically creates an active
successor, excluding members who opted out. Deposits are carried into the
successor only when at least two eligible members remain and each has the full
configured deposit. Otherwise the circle completes as usual and refunds all
remaining deposits. Existing creation entry points leave auto-renewal disabled.

When `invite_only` is true, joining requires one of two creator-controlled
credentials (#38): a per-address invitation from `invite` (see below), or an
invite code whose SHA-256 hash the creator set with `set_invite_code` (the
code itself is the 32-byte value whose hash is stored on-chain). Either one
authorises the join. If neither does, the join reverts `Unauthorized` when a
code hash is set, or `NotInvited` when the creator relies on the allow-list
alone. An address the creator invites needs no code, even if a code hash is
also set.

`MAX_CIRCLE_SIZE` exists because `settle_cycle` walks every member several
times, so its cost grows with the circle; the cap keeps one settlement inside
Stellar's per-transaction resource limits.

`max_misses` is the number of missed cycles after which `settle_cycle` exits a
member: after that cycle's slash, what is left of their deposit is returned,
they are marked `exited`, a `circle`/`exited` event is emitted and a default is
reported to `reputation`. An exited member is out of the rotation like a
defaulted one. If the miss that reaches the limit also exhausts the deposit,
the member defaults instead (there is nothing left to return). `0` means no
limit.

### `join(circle_id, member)`

Escrows `member`'s deposit and appends them to the join order. Requires `member`
auth. **Activates the circle automatically** when it reaches `size`, emitting a
`circle`/`circle_activated` event with `(circle_id, started_at, member_count)`
(#233) alongside the legacy bare-id `circle`/`start` event.

Reverts: `NotFound`, `BadStatus` (not `Open`), `AlreadyMember`, `CircleFull`,
`NotInvited`/`Unauthorized` (invite-only circle, see above), `TooManyDefaults`
(`max_defaults` gate, #39), `ScoreTooLow` (`min_score` gate), `Paused` (#34),
`JoinClosed` (the circle's `join_deadline` has passed, #35).

### `invite(circle_id, creator, member)`

Creator only, while `Open` and `invite_only`: adds `member` to the
creator-managed allow-list (`DataKey::Invited(circle_id, member)`), so they
may `join` with no invite code. The invitation is single-use — joining
consumes it — and inviting an address that has not joined yet is idempotent.
Emits `circle`/`invite` with `(circle_id, creator, member)`. Requires
`creator` auth.

Reverts: `NotCreator`, `BadStatus` (not `Open`, or not `invite_only`),
`AlreadyMember`.

### `is_invited(circle_id, member) -> bool`

Whether `member` currently holds an unused invitation to the circle.

### `join_circle(circle_id, member, invite_code: Option<BytesN<32>>)`

Like `join`, with an optional invite code. Invite-only circles require a code
whose SHA-256 hash matches the hash set by the creator; missing or incorrect
codes revert `Unauthorized`. Non-invite circles ignore the supplied code.

### `update_circle_metadata(circle_id, creator, name, description)`

The creator can update the name and optional description while the circle is
Open. The same 64-byte name and 256-byte description limits apply as at
creation. Requires `creator` auth.

### `set_invite_code(circle_id, creator, hash)`

The creator can set or rotate the SHA-256 hash used for an invite-only circle
while it is Open. Requires `creator` auth.

## Leaving and cancelling (Open circles only)

### `leave(circle_id, member)`

A member leaves an `Open` circle and is refunded in full, and a `leave` event
`(id, member)` is emitted so an indexer sees the departure. Requires `member`
auth. The creator may leave only when they are the sole member, which cancels
the circle exactly as `cancel` does (#37).

Reverts: `NotMember`, `IsCreator` (a creator with other members must `cancel`
or `transfer_creator` first), `BadStatus`.

### `transfer_creator(circle_id, creator, new_creator)` (#36)

Hands the creator role of an `Open` circle to another member. Requires auth from
**both** addresses. Join order, and so payout order, does not change; the old
creator becomes an ordinary member and may `leave`. The circle moves from the old
creator's open-circle count to the new one's. Emits `creator`.

Reverts: `NotCreator`, `BadStatus`, `NotMember`, `BadParams` (already the
creator), `OpenCircleCapExceeded` (the new creator is at the cap).

### `expire(circle_id)` (#35)

Set `CircleParams.join_deadline` (a future ledger timestamp) to bound how long a
circle waits to fill. Joins are accepted up to and including that second. After
it, **anyone** may call `expire`, which refunds every member's deposit and marks
the circle `Cancelled`, so deposits are not stranded by an absent creator. Emits
`expire` followed by the usual cancel events.

Reverts: `NotFound`, `BadStatus` (not `Open`, or no deadline), `NotDue` (the
deadline has not passed).

### `remove_member(circle_id, creator, member)`

The creator removes a member from an `Open` circle. The member's remaining
deposit is refunded in full and their record is deleted (like `leave`), so they
may join again later as a new member at the end of the join order. The remaining
members keep their relative order, so payout order is unchanged. Requires
`creator` auth.

The creator cannot remove themselves — that would orphan the circle, so they must
`cancel` instead.

Reverts: `NotCreator`, `BadStatus` (not `Open`), `IsCreator`, `NotMember`.

### `cancel(circle_id, creator)`

The creator cancels an `Open` circle, refunding every member's deposit. Each
refunded member's `deposit_remaining` is set to `0`, so `get_member` reflects the
refund. Moves the circle to `Cancelled`. Requires `creator` auth.

Reverts: `NotCreator`, `BadStatus`.

## Running the circle (Active)

### `contribute(circle_id, member)`

Pays this cycle's `contribution` into escrow. Requires `member` auth.

Reverts: `BadStatus` (not `Active`), `NotMember`, `Defaulted`, `Exited`,
`AlreadyPaid`.

### `opt_out_of_renewal(circle_id, member)`

An authenticated member of an auto-renewing `Active` circle can permanently
opt out of the next successor. The opt-out event is `renewal_optout`; the member
is refunded when the current circle completes. If fewer than two members remain
eligible, or any eligible member no longer has the full deposit, no successor
is created and all remaining deposits are refunded. Reverts `NotMember` for a
non-member and `BadStatus` unless the circle is active and configured to renew.

### `contribute_for(circle_id, payer, member)`

Sponsor payment (#40): `payer` authorises and funds this cycle's
`contribution` transfer; `member` — who need not sign — is marked paid.
All of `contribute`'s member checks apply to `member`, so a defaulted or
exited member is still rejected and an already-paid member reverts
`AlreadyPaid`. Emits the usual `contrib` event for `member` plus a
`contrib_for` event with `(circle_id, payer, member, cycle)` naming both
addresses. Auto-settle triggers exactly as in `contribute`, with `payer`
as keeper. Requires `payer` auth only.

### `receive_transfer(token, from, amount, circle_id, member?)` (#342)

The entry point for an incoming token transfer: what a wallet, router or token
wrapper calls *instead of* a bare `transfer` to the circle, so the contract can
match the transfer to a circle and a member and credit it in one step.

SEP-41 tokens never call the recipient of a transfer, so a contract cannot react
to a plain `transfer`, and it must not take a caller's word that one happened.
This call therefore does not observe a transfer, it performs it: the contract pulls
`amount` of `token` from `from` (who authorises exactly this call) and credits
`member`, who defaults to `from`. Nothing is credited that did not arrive.

An unexpected transfer is rejected and moves nothing:

| Case | Error |
| --- | --- |
| `token` is not the circle's token | `WrongToken` (29) |
| `amount` is not exactly one `contribution` | `WrongAmount` (30) |
| no such circle / not `Active` / not a member / defaulted / exited / already paid / paused | the same errors `contribute` raises |

Emits `contrib` for the credited member (and `contrib_for` when `member`
differs from `from`) plus `received` with the token and amount. Requires `from`
auth. Tokens sent to the circle's address with a bare `transfer` are **not**
observed and **not** credited.

### Anchor deposits (#341)

Lets a member contribute with fiat through a SEP-24 or SEP-31 anchor. The flow,
and why it is built this way, is in [Anchor deposits](../design/anchor-deposits.md).

| Function | Who | What |
| --- | --- | --- |
| `set_anchor(anchor, allowed)` | admin | Allow or remove an anchor. Emits `anchor_set`. |
| `is_anchor(anchor) -> bool` | anyone | Whether the address is an allowed anchor. |
| `open_anchor_deposit(anchor, circle_id, member, deposit_ref, timeout_secs)` | the anchor | Record that `member` is paying one contribution through this anchor. `deposit_ref` is the anchor's unique reference (for example the SHA-256 of its SEP-24 transaction id); `timeout_secs` is 60 to 604,800. Holds and moves nothing. Emits `anchor_open`. |
| `confirm_anchor_deposit(anchor, deposit_ref)` | the same anchor | The fiat completed: pull one `contribution` from the anchor and credit the member, as `contribute_for` does with the anchor as sponsor. Emits `anchor_conf`, `contrib` and `contrib_for`. |
| `expire_anchor_deposit(deposit_ref)` | anyone | Close a pending deposit whose timeout has passed. Nothing to refund. Emits `anchor_exp`. |
| `get_anchor_deposit(deposit_ref) -> AnchorDeposit` | anyone | `{ anchor, circle_id, member, amount, opened_at, expires_at, status }`, where `status` is `Pending`, `Confirmed` or `Expired`. |

Errors: `NotAnchor` (31), `AnchorDepositExists` (32), `AnchorDepositNotFound` (33),
`AnchorDepositClosed` (34), `AnchorDepositExpired` (35), `AnchorDepositNotExpired` (36),
plus `BadParams` for a timeout out of range and the usual circle and member errors.
A deposit may be confirmed up to and including the second `expires_at`.

### `expected_contribution(circle_id, member) -> Option<(Address, i128)>` (#342)

View: the token and amount a transfer must carry to be credited to `member`
right now, or `None` when the circle is not `Active`, the address is not an
active member, or the member has already paid this cycle. Call it before
`receive_transfer` to build the transfer.

### `prepay_contribution(circle_id, member, cycles)` (#41)

Escrows contributions for several cycles at once. `cycles` counts from the
earliest unpaid cycle: the current cycle if unpaid (marked paid
immediately), otherwise the next cycle. The rest are stored in
`MemberState::prepaid_cycles` and applied automatically — the member counts
as paid, no action needed — when each of those cycles becomes current, in
`settle_cycle`/`force_skip_cycle` advancement. Prepaid balances are bounded
by the cycles the circle has left (`size - current_cycle`, counting any
balance already held) and by `cycles >= 1`; violations revert `BadParams`.
If the circle completes before every prepaid cycle is consumed (defaults
can shorten the rotation), the unconsumed balance is refunded to the member
at completion (`prepaid_refunded` event), so prepayment never strands
funds. Emits `circle`/`prepaid` with `(circle_id, member, cycles, amount)`.
Requires `member` auth.

### `get_prepaid_cycles(circle_id, member) -> u32`

How many future cycles after the current one `member` has already funded.
Reverts `NotMember` for non-members.

### `settle_cycle(circle_id)`

**Permissionless.** Collects the pot, slashes and defaults members who missed,
pays the next recipient in join order, and either advances the cycle or completes
the circle. See [Settlement](../design/settlement.md) for the full algorithm.

Reverts: `BadStatus` (not `Active`), `NotDue` (cycle not yet due).

Takes no caller address and performs no auth on the invoker — whoever submits it
pays the fee and nothing more. When it reports outcomes to `reputation` it signs
as the circle contract itself and passes the circle id as the report `context`
(see [reputation](reputation.md)).

### `settle_if_due(circle_id, keeper) -> bool`

**Permissionless**, for circles created with `auto_settle = true`; meant for a
keeper bot to call on a schedule. If the circle is `Active`, has
`auto_settle = true` and its cycle is due by the same rule as `settle_cycle`
(everyone active has paid, or the deadline plus grace has passed), it settles
exactly as `settle_cycle` does, with the same events and keeper reward to
`keeper`, and returns `true`. Otherwise it returns `false` and changes nothing:
it never reverts `BadStatus` or `NotDue`.

Reverts: `NotFound` (unknown circle id).

### `set_open_circle_cap(cap)`

Admin only: sets the cap on the number of `Open` circles a single creator may
have at once. `u32::MAX` means no cap (the initialization default). Requires
`config.admin` auth.

### `set_min_contribution(amount)`

Admin only: sets `config.min_contribution`, the smallest `contribution` a new
circle may have, so circles of dust amounts cannot inflate ledger state. `0`
means no floor (the initialization default). Circles that already exist are not
affected. Requires `config.admin` auth.

Reverts: `BadParams` (negative `amount`).

## Authorization, precisely

Every state-changing function authenticates the acting address with
`require_auth()` — the sole intentional exception is permissionless
`settle_cycle`. Each auth entry has the shape
`[signer, { function: { contract_fn { contract_address, function_name, args } }, sub_invocations: [...] }]`;
inner calls (token transfers, reports to `reputation`) appear as nested
sub-invocations under the signer's entry.

| Function | Signs with `require_auth` | Auth tree shape |
| --- | --- | --- |
| `__constructor(admin, reputation)` | the deployer, as part of deployment | none |
| `create_circle(creator, …)` | `creator` | `[creator, { contract_fn { this, `create_circle`, [...] } }]`; plus a token `transfer` sub-invocation under `creator` when `deposit > 0` |
| `create_circle_with_grace(creator, …)` | `creator` | Same as `create_circle`, with `grace_secs` included in the function arguments |
| `join(circle_id, member)` | `member` | `[member, { contract_fn { this, `join`, [...] } }]`; plus a token `transfer` sub-invocation under `member` when `deposit > 0` |
| `leave(circle_id, member)` | `member` (not the creator) | `[member, { contract_fn { this, `leave`, [...] } }]`; plus a refund transfer sub-invocation |
| `remove_member(circle_id, creator, member)` | `creator` | `[creator, { contract_fn { this, `remove_member`, [...] } }]`; plus a refund transfer sub-invocation |
| `cancel(circle_id, creator)` | `creator` | `[creator, { contract_fn { this, `cancel`, [...] } }]`; plus one refund transfer sub-invocation per member |
| `contribute(circle_id, member)` | `member` | `[member, { contract_fn { this, `contribute`, [...] } }]`; plus a token `transfer` sub-invocation |
| `settle_cycle(circle_id)` | nobody — permissionless | none; the invoker only pays the fee |
| `settle_if_due(circle_id, keeper)` | nobody — permissionless | none; the invoker only pays the fee |
| `set_open_circle_cap(cap)` | `config.admin` | `[admin, { contract_fn { this, `set_open_circle_cap`, [cap] } }]` |
| `set_min_contribution(amount)` | `config.admin` | `[admin, { contract_fn { this, `set_min_contribution`, [amount] } }]` |
| `propose_admin(admin, new_admin)` | `admin` (must equal `config.admin`) | `[admin, { contract_fn { this, `propose_admin`, [admin, new_admin] } }]` |
| `accept_admin(new_admin)` | `new_admin` (must be the pending admin) | `[new_admin, { contract_fn { this, `accept_admin`, [new_admin] } }]` |
| `upgrade(admin, new_wasm_hash)` | `admin` (must equal `config.admin`) | `[admin, { contract_fn { this, `upgrade`, [admin, new_wasm_hash] } }]` |
| `get_*` views | none — read-only simulations | none |

`settle_cycle` also invokes `reputation::report_completion` /
`reputation::report_default` as `this` (the circle contract), so those
cross-contract calls appear as
`[circle_id, { contract_fn { reputation, ... } }]` entries; `reputation`
verifies `reporter.require_auth()` — satisfied by contract auth — and its
reporter allow-list.

The committed `test_snapshots/` files record the exact auth trees the test host
emits for each test; the auth assertion tests
(`unauthorized_reporter_panics`, `revoked_reporter_panics`,
`non_admin_set_reporter_panics`, `non_creator_cancel_panics` and the
`#should_panic` guard tests) are the source of truth for who must sign.

## Views

Read-only. In practice these are called as RPC simulations by the SDK and
indexer.

| Function | Returns |
| --- | --- |
| `get_circle(circle_id) -> Circle` | Full circle record. Reverts `NotFound`. |
| `is_auto_renewing(circle_id) -> bool` | Whether completion can create a successor. Reverts `NotFound`. |
| `renewal_parent(circle_id) -> Option<u32>` | The completed circle that created this one, if it was renewed. |
| `get_members(circle_id) -> Vec<Address>` | Members in join order, or shuffle order after randomized activation. |
| `get_member(circle_id, member) -> MemberState` | `deposit_remaining`, `received`, `defaulted`, `misses`, `exited`, `prepaid_cycles`. |
| `get_prepaid_cycles(circle_id, member) -> u32` | Future cycles already funded by `prepay_contribution` (#41). |
| `get_deposit_remaining(circle_id, member) -> i128` | The member's remaining escrowed deposit (their `deposit_remaining`); `0` for an unknown circle or member. Read-only — does not extend TTL (#235). |
| `get_circles(start, limit) -> Vec<(u32, Circle)>` | One page of circles by id. Ids are dense (`0 .. total_circles-1`) and cancelled circles stay in the page with status `Cancelled`, so pages are full (`min(limit, 50)`) until the id range ends — a short page means exhausted, never sparse (#236). |
| `get_circles_paged(start, limit) -> (Vec<(u32, Circle)>, bool)` | As `get_circles`, plus `has_more`: whether more circle ids exist beyond the returned page (#236). |
| `get_member_contributed(circle_id, member) -> bool` | Whether the member paid in the current cycle; false for unknown circles or non-members. |
| `get_payout_order(circle_id) -> Vec<Address>` | Full payout queue, including randomized or explicitly configured order; empty for unknown circles. |
| `cycle_deadline(circle_id) -> u64` | Unix seconds by which the current cycle must settle, or `0` when the circle is not `Active` (`Open`, `Completed` or `Cancelled`): no cycle is running, and an `Open` circle has no start time to count from. |
| `total_circles() -> u32` | Count of circles ever created. Ids are `0 .. total-1`. |

## Types

```rust
enum CircleStatus { Open, Active, Completed, Cancelled }

struct Circle {
    creator: Address,
    token: Address,        // SAC
    contribution: i128,    // raw units, > 0
    deposit: i128,         // raw units, >= 0
    size: u32,             // >= 2
    period_secs: u64,      // MIN_PERIOD_SECS..=MAX_PERIOD_SECS
    status: CircleStatus,
    started_at: u64,       // 0 while Open
    current_cycle: u32,    // 0-based
    slashed_total: i128,   // raw units, sum of all slashes in settle_cycle
    ended_at: u64,         // set on completion or cancel; 0 until then
    name: Bytes,           // UTF-8, at most 64 bytes
    description: Option<Bytes>, // UTF-8, at most 256 bytes
    invite_only: bool,
    invite_hash: Option<BytesN<32>>,
}

struct MemberState {
    deposit_remaining: i128,
    received: bool,
    defaulted: bool,
    misses: u32,           // cycles missed at settlement
    exited: bool,          // exited after reaching the circle's max_misses
    prepaid_cycles: u32,   // future cycles already funded via prepay_contribution (#41)
}
```

All amounts are `i128` raw token units. There is no floating point anywhere in the
contract. See [Errors](errors.md) and [Events](events.md) for the full tables.
