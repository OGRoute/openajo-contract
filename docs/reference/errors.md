# Errors

Both contracts use `#[contracterror]` enums with explicit `u32` codes. A failed
call surfaces to clients as `Error(Contract, #N)`, where `N` is the code below.
The [SDK](https://github.com/OGRoute/openajo-app) decodes these into typed values
and human messages — branch on the code, never on the message text.

Codes are **stable**. Do not renumber them; the SDK, indexer, and any integrator
map against these numbers.

## Mapping a code to a message

Each contract's `Error` enum has a unique code for every variant (a test fails
if two share one), and in Rust a code maps both ways:

```rust
circle::Error::from_code(4)           // Some(Error::BadStatus)
circle::Error::BadStatus.message()    // "the circle is not in the right state for this action"
```

Clients that are not Rust read the tables below. They are checked by the test
suite against the enums, so they cannot drift: adding a variant without a row
here fails `cargo test`. Branch on the code, never on the message text, which
may be reworded.

### The two contracts share numbers

`circle` and `reputation` each number their errors from 1, so `Error(Contract, #7)`
means `CircleFull` from one and `InvalidDecay` from the other. The code is unique
*within* a contract; to know which contract raised it, read the contract address
on the failed call's diagnostic event, or the contract you invoked. A
`circle` call that fails inside the `reputation` contract it calls reports
`reputation`'s code. The numbers are not made globally unique because renumbering
a published code breaks every consumer (see below).

## `circle`

| Code | Name | Raised when |
| --- | --- | --- |
| 1 | `NotInitialized` | Reserved: the constructor sets the configuration, so it cannot be missing |
| 2 | `AlreadyInitialized` | Unused since the constructor replaced `initialize`; the code stays reserved |
| 3 | `NotFound` | The circle id does not exist |
| 4 | `BadStatus` | The circle is in the wrong state for the action (e.g. joining a non-`Open` circle, contributing to a non-`Active` one) |
| 5 | `AlreadyMember` | The address is already in the circle |
| 6 | `NotMember` | The address is not a member |
| 7 | `CircleFull` | The circle already has `size` members |
| 8 | `AlreadyPaid` | The member already contributed this cycle |
| 9 | `Defaulted` | The member has defaulted and cannot contribute |
| 10 | `NotDue` | `settle_cycle` called before the cycle is due |
| 11 | `IsCreator` | The creator tried to `leave` or `remove_member` themselves (must `cancel`) |
| 12 | `BadParams` | Invalid `create_circle` parameters (including `size > MAX_CIRCLE_SIZE`, metadata over the UTF-8 byte limit, or `contribution` below `config.min_contribution`), or a negative `set_min_contribution` amount |
| 13 | `NotCreator` | A non-creator tried a creator-only action |
| 14 | `OpenCircleCapExceeded` | The creator already has `open_circle_cap` Open circles |
| 15 | `NotStarted` | A contribution before the circle's scheduled start time |
| 16 | `CannotSwap` | `swap_positions` where either member has already received the pot or defaulted |
| 17 | `FeeTooHigh` | `set_fee` with `fee_bps` above `MAX_FEE_BPS` |
| 18 | `BadOrder` | `set_payout_order` where the order does not list every member exactly once |
| 19 | `Exited` | The member was exited after reaching the circle's `max_misses` and cannot contribute or hold a payout position |
| 20 | `Reentrant` | `settle_cycle` was re-entered (for example through a token callback) |
| 21 | `ScoreTooLow` | `join` by an address whose reputation score is below the circle's `min_score` gate (#263) |
| 22 | `TokenNotAllowed` | `create_circle` with a token that is not on the allow-list while the allow-list is enabled (#260) |
| 23 | `Unauthorized` | `join_circle` used a missing or incorrect invite code for an invite-only circle |
| 24 | `NotInvited` | `join` by an address the creator has not invited, on an invite-only circle with no invite code set (#38) |
| 25 | `TooManyDefaults` | `join` by an address whose recorded defaults exceed the circle's `max_defaults` gate (#39) |
| 26 | `Paused` | Creating, joining, contributing or prepaying while the admin has the contract paused (#34) |
| 27 | `JoinClosed` | `join` after the circle's `join_deadline` (#35) |
| 28 | `Overflow` | An amount or time computed from caller-supplied values would not fit its type: `prepay_contribution` with `contribution * cycles` too large, or a circle whose `size * period_secs` overflows a timestamp (#344) |
| 29 | `WrongToken` | `receive_transfer` was given a token other than the circle's token (#342) |
| 30 | `WrongAmount` | `receive_transfer` was given an amount other than the circle's contribution (#342) |
| 31 | `NotAnchor` | An anchor-deposit call from an address that is not an allowed anchor, or from a different anchor than the one that opened the deposit (#341) |
| 32 | `AnchorDepositExists` | `open_anchor_deposit` with a reference that is already in use (#341) |
| 33 | `AnchorDepositNotFound` | No anchor deposit has this reference (#341) |
| 34 | `AnchorDepositClosed` | The anchor deposit is no longer pending: it was already confirmed or expired (#341) |
| 35 | `AnchorDepositExpired` | `confirm_anchor_deposit` after the deposit's timeout (#341) |
| 36 | `AnchorDepositNotExpired` | `expire_anchor_deposit` before the deposit's timeout has passed (#341) |
| 37 | `NotAdmin` | The `admin` argument to `upgrade` or `propose_admin` is not the stored admin (#30, #32) |
| 38 | `NotPendingAdmin` | `accept_admin` has no matching pending proposal for the caller (#32) |
| 39 | `CircleCountOverflow` | The global circle counter would overflow `u32` on the next `create_circle` (#353) |
| 40 | `BonusPoolInsufficient` | An eligible early contribution cannot be rewarded because the token's bonus pool is underfunded (#359) |
| 41 | `DisputeWindowClosed` | `dispute_settlement` after the dispute window has closed, or on a circle with no window (#357) |
| 42 | `AlreadyDisputed` | `dispute_settlement` by a non-member, on a cycle not yet settled, or one already disputed (#357) |
| 43 | `TimeLockActive` | `resume_circle` called before the recovery time-lock has elapsed (#273) |
| 44 | `NotDelegate` | `contribute_for_delegate` called by an address without a prior `approve_delegate` approval (#274) |

## `reputation`

| Code | Name | Raised when |
| --- | --- | --- |
| 1 | `NotInitialized` | Reserved: the constructor sets the configuration, so it cannot be missing |
| 2 | `AlreadyInitialized` | Unused since the constructor replaced `initialize`; the code stays reserved |
| 3 | `NotAdmin` | A non-admin called `set_reporter`, `upgrade`, `propose_admin` or `correct` |
| 4 | `NotReporter` | A non-allow-listed contract tried to report |
| 5 | `BatchTooLarge` | `get_reputations` was given more than `MAX_BATCH` (50) members |
| 6 | `NotContractAddress` | `set_reporter` was given a plain account instead of a contract |
| 7 | `InvalidDecay` | `set_decay` with `retained_bps` above 10,000 |
| 8 | `InvalidAmount` | `configure_staking` with a `unit` that is not positive; `stake` or `unstake` with an amount that is not positive, `stake` that overflows the balance, or `unstake` of more than the balance |
| 9 | `StakingDisabled` | `stake` or `unstake` before `configure_staking` |
| 10 | `StakeConfigured` | `configure_staking` after staking is already configured |
| 11 | `StakeLocked` | `unstake` while the member's stake is still locked |
| 12 | `NotPendingAdmin` | `accept_admin` has no matching pending proposal for the caller (#32) |
| 13 | `InvalidAttestation` | An attestation's payload or signature does not verify (#354) |
| 14 | `AttestationExpired` | The attestation is past its expiry ledger (#354) |
| 15 | `AttestorKeyNotSet` | No attestor public key has been configured (#354) |
| 16 | `InvalidAttestationTtl` | The attestation lifetime is zero or out of range (#354) |
| 17 | `InvalidTierThresholds` | The tier thresholds are not strictly increasing (#353) |
| 18 | `SameCoMember` | A member was listed as its own co-member (#355) |
| 19 | `SocialGraphOverflow` | The social-graph counter would overflow (#355) |
| 20 | `SocialGraphIncomplete` | The social-graph record is missing an expected entry (#355) |

## A note for contributors

When adding a new error, append it with the next free number rather than inserting
one in the middle, because inserting shifts every code after it and silently breaks
every consumer. Then add it to `Error::ALL`, give it a `message()`, and add its row
to the table above: each of those is checked by a test, so forgetting one fails
`cargo test`. Adding rustdoc that documents which error each function can panic
with is [issue #4](https://github.com/OGRoute/openajo-contract/issues/4).
