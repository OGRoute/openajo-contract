# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Crate versions in `contracts/*/Cargo.toml` (`circle`, `reputation`) bump only on an
**interface change** (function signatures, storage layout, error codes, event
shapes, authorization rules). Internal changes — refactors, dependency upgrades,
CI/docs changes, or redeployments that ship the same interface — are recorded
here without a version bump.

## [Unreleased]

### Changed

- **Interface change.** Both contracts are set up by a `__constructor` instead
  of `initialize`, so nobody can set the admin or the reputation contract
  between deployment and setup, and no uninitialized instance exists (#18, #19).
- **Interface change (event).** `circle` publishes `("circle", "report_failed")`
  with `(id, member, was_default)` when a reputation report does not go through.

### Fixed

- `circle`: settlement and forced skips no longer revert when the reputation
  call fails, for example after the reporter is revoked (#20). The outcome is
  published as `report_failed` and the reputation admin can repair the record
  with `correct`.
- `circle`: `period_secs` is capped at `MAX_PERIOD_SECS` (365 days), so the
  deadline arithmetic cannot overflow and lock a circle (#21).

### Added

- **Interface change.** `reputation`: `batch_report_completion(reporter,
  members, context)` and `batch_report_default(reporter, members, context)` —
  report an outcome for many members in one call. Equivalent to the matching
  sequence of single calls (same counters, same history, one event per member);
  the single entry points are unchanged and stay. `circle`'s settlement now
  uses them, so a cycle that reports several defaults, and a completion that
  reports a whole circle, cost one cross-contract call instead of one per
  member. (#225)
- **Interface change.** `reputation`: per-outcome history. Every report appends
  a `ReputationRecord { outcome, context, at }` under the new `HistRec(member,
  index)` key, counted by `HistLen(member)`, and two views read it:
  `get_history(member, offset, limit) -> Vec<ReputationRecord>` (page size
  clamped to the new `MAX_HISTORY_PAGE` = 100, empty for an unknown member,
  every record read refreshes its TTL) and `get_history_len(member) -> u32`.
  `correct` still adjusts only the counters. (#226)
- **Interface change.** `circle`: `post_payout_lock_secs` on `CircleParams` and
  `Circle` (`0` = no lock), and `received_at` on `MemberState`. A member who
  has been paid may now `leave` an `Active` circle once that long has passed
  since their payout: they are marked `exited` with the rest of their deposit
  returned and `circle`/`exited` emitted, as a `max_misses` exit already does.
  Inside the lock window `leave` reverts `BadStatus`, which is also what a
  member still owed a payout gets, as before. `force_skip_cycle` stamps
  `received_at` on the member whose turn it forfeits. (#227)
- **Interface change.** `circle`: `slash_bps` on `CircleParams` and `Circle`,
  with the new public constant `MAX_SLASH_BPS` (10 000). A missed contribution
  now slashes `contribution * slash_bps / 10_000`, capped at the remaining
  deposit; the member defaults when the deposit cannot cover even that. The
  default and the value used by `create_circle` and `create_circle_with_grace`
  is `MAX_SLASH_BPS`, so unchanged behaviour. `create_circle*` reverts
  `BadParams` above the cap. (#228)
- CI: a testnet deploy preview per PR (#337), a daily `cargo audit` that opens an issue per new advisory (#338), and a WASM size delta comment (#339).
- Tests running the circle against both a Stellar Asset Contract and a custom token, and `docs/reference/tokens.md` with the token requirements (#340). No contract change.
- CI runs on stable and nightly Rust; only nightly may fail (#246).
- `scripts/check-public-docs.sh` fails when a `pub fn` in a crate's `lib.rs`
  has no doc comment (#245). The five undocumented `circle` views are now documented.

### Fixed

- `circle`: `cycle_deadline` returns `0` for a circle that is not `Active`. For an
  `Open` circle `started_at` is `0`, so it used to return `period_secs`, a date in
  1970 that clients showed as an already-passed deadline; a `Completed` circle
  used to keep reporting its last cycle's deadline (#22).
- `circle`: the `Circle`, `Members`, member and payout-order entries, and the
  instance, are extended to cover at least one full cycle plus grace whenever
  `contribute` or a settlement touches them, and every member's entry is extended
  when the circle activates. Writes alone gave them about 30 days, so a circle with
  a longer period could have entries archived while holding funds (#23).
- `circle`: `join`, `contribute` (and `contribute_for`), `prepay_contribution`,
  `settle_cycle`/`settle_if_due`, `force_skip_cycle`, `leave`, `cancel`,
  `remove_member`, `expire`, `invite`, `set_invite_code` and
  `update_circle_metadata` now extend the instance TTL. Only `initialize` and
  `create_circle` did, so an idle contract could lose its config while circles ran
  (#24).

- **Interface change (error codes).** `circle`: new error `Overflow` (code 28), for
  `prepay_contribution` when `contribution * cycles` does not fit, and for a
  circle whose `size * period_secs` overflows a timestamp, which `create_circle*`
  now refuses up front. Both used to be raw arithmetic panics with no error code
  (#344). Existing codes are unchanged, so this is a patch-level addition:
  `circle` and `reputation` move to 0.4.2 together.
- Failures are structured and say where (#344). Every error is raised through
  `errors::fail`, which logs the function, circle and address involved before
  failing with the same error code as before; the log is compiled out of the
  release build. The three `unwrap()`s in production code are gone, and a test fails
  if an `unwrap`, `expect`, `panic!` or bare `panic_with_error!` returns. New
  `release-with-logs` build profile; see
  [Diagnosing a failed call](docs/building/build-and-test.md#diagnosing-a-failed-call).
- **Interface change (storage layout).** `circle`: `Paid` flags moved from
  temporary to persistent storage, with a TTL derived from the cycle deadline and
  grace period (#17). Before, a flag could expire before a long cycle settled,
  slashing a member who had paid and stranding their contribution. `circle` and
  `reputation` are now `0.4.0`.

### Changed

- `circle`: the protocol fee and keeper reward split is a pure, unit-tested
  function, `settlement::apply_fees` (#247). Amounts are unchanged.
- `circle`, `reputation`: the basis-point divisor is the public constant
  `BPS_DENOMINATOR` instead of `10_000` literals (#248).
- Both contracts define their events with `#[contractevent]` instead of the
  deprecated `Events::publish` (#12). Topics and data are unchanged; the events
  now also appear in the contract spec.

### Added

- `circle`: `set_metrics_interval` / `get_metrics` and a `("circle", "metrics")`
  event published every N-th settlement with active circles, total circles,
  settlements processed and the contract's balance of the settled circle's token
  (#345). Off until the admin sets an interval. A new event and functions are an
  interface change; the crate version is left for the maintainers to bump.

- docs: TLA+ specification of the circle lifecycle with a bounded executable
  cross-check (#346) and an economic model of each participant role (#347).

- **Interface change (0.4.2).** `circle`: a `leave` event `(circle, leave)` with
  data `(id, member)`, emitted when a member leaves an open circle (#25). Nothing
  existing changes. `circle` and `reputation` are now `0.4.2`. The indexer in
  `openajo-app` needs to handle it.

- **Interface change (new functions, errors, events and storage).** `circle`: anchor deposits
  for fiat on-ramps through SEP-24/SEP-31 anchors (#341): `set_anchor`, `is_anchor`,
  `open_anchor_deposit`, `confirm_anchor_deposit`, `expire_anchor_deposit` and
  `get_anchor_deposit`. The admin allows anchors; an anchor opens a pending deposit
  with a timeout, and confirming it pulls one contribution from the anchor and credits
  the member. Nothing is held while pending, so a timeout needs no refund. New errors
  31 to 36 and events `anchor_set`, `anchor_open`, `anchor_conf`, `anchor_exp`. See
  [Anchor deposits](docs/design/anchor-deposits.md).
- **Interface change (new function, errors and event).** `circle`: `receive_transfer`
  and the view `expected_contribution` (#342). `receive_transfer` is the call a wallet,
  router or token wrapper makes instead of a bare `transfer`: it pulls exactly one
  `contribution` of the circle's token from the sender, credits the named member
  (default: the sender), and emits `contrib` plus a new `received` event. SEP-41
  tokens never call a recipient, so the contract performs the transfer rather than
  trusting a claim that one happened, and rejects the wrong token (`WrongToken`, 29)
  or amount (`WrongAmount`, 30). Bare transfers to the circle are still not observed.
- `circle` and `reputation`: every error now has a stable code lookup
  (`Error::from_code`, `Error::code`) and a human-readable `Error::message`, with
  `Error::ALL` listing the variants (#343). Tests fail if two errors share a code,
  a variant is missing from `ALL`, or `docs/reference/errors.md` stops matching the
  enums. No code changed, so no version bump. The error reference is now complete
  (it listed 20 of 27 `circle` codes and 4 of 11 `reputation` codes) and says that the two
  contracts number their errors independently.
- Reputation 0.4.1 adds configurable recency weights and optional token staking
  with proportional slashing. Circle shares the version and keeps its existing
  reputation reader. See the [scoring rules](docs/design/reputation.md).

- **Interface change (0.3.0).** `circle`: admin emergency pause (#34).
  `set_paused`/`is_paused`; creating, joining, contributing and prepaying revert
  with the new `Paused (26)`. Leaving, cancelling, expiring and settling are
  never blocked, so deadlines keep running and missed cycles still slash.
- **Interface change.** `circle`: optional `join_deadline` on `Circle` and
  `CircleParams`, with permissionless `expire` refunding an unfilled circle (#35);
  new `JoinClosed (27)` and `expire` event. Callers building `CircleParams` must
  now supply the field (`None` keeps the old behaviour).
- **Interface change.** `circle`: `transfer_creator` (#36), with a `creator`
  event.
- `circle`: a creator who is the only member may `leave`, which cancels the
  circle instead of reverting with `IsCreator` (#37).

- **Interface change.** `circle`: creator-managed invite allow-list for
  invite-only circles (#38). `invite(circle_id, creator, member)` (creator
  only, while `Open`) records `DataKey::Invited(circle_id, member)`; an
  invited address may `join` with no invite code, and the invitation is
  consumed by joining. New error `NotInvited (24)` for an uninvited join to
  an invite-only circle with no code hash set (an uninvited join where a code
  hash *is* set still reverts `Unauthorized`); new `invite` event
  `(id, creator, member)` and `is_invited` view.
- **Interface change.** `circle`: optional `max_defaults` reputation gate on
  `Circle`/`CircleParams` (#39). `None` (the default) imposes no gate — the
  base layer stays open; `Some(n)` makes `join` read `reputation.get_reputation`
  and revert `TooManyDefaults (25)` when the joiner's recorded defaults exceed
  `n`. See `docs/design/reputation.md`.
- **Interface addition.** `circle`: `contribute_for(circle_id, payer, member)`
  (#40) — a sponsor authorizes and funds a member's contribution; the member
  is marked paid and all member checks (defaulted/exited/already-paid) still
  apply. Emits the usual `contrib` event plus a new `contrib_for` event
  `(id, payer, member, cycle)`. Additive for existing indexer consumers; the
  new event needs a linked indexer issue in `openajo-app`.
- **Interface change.** `circle`: `prepay_contribution(circle_id, member,
  cycles)` (#41) — escrow several cycles' contributions up front. Prepaid
  cycles are stored in the new `MemberState.prepaid_cycles` field, applied
  automatically when their cycle becomes current (settlement counts them as
  paid), bounded by the cycles the circle has left, and refunded
  (`prepaid_refunded` event) if the circle completes before they are consumed.
  New `prepaid` event `(id, member, cycles, amount)` and `get_prepaid_cycles`
  view.

- **Interface change.** `circle`: `settle_if_due(circle_id, keeper) -> bool`, a
  permissionless crank for `auto_settle` circles. It settles exactly like
  `settle_cycle` (same events, same keeper reward) when the cycle is due, and
  otherwise returns `false` without reverting. `settle_cycle` and
  `settle_if_due` share one due rule (`settlement::cycle_is_due`). (#232)
- **Interface change.** `circle`: `MAX_CIRCLE_SIZE = 500`. `create_circle*`
  reverts `BadParams` for a larger `size`, so one settlement stays within
  Stellar resource limits. (#231)
- **Interface change.** `circle`: admin-only `set_min_contribution(amount)` and
  `GlobalConfig.min_contribution` (default `0`, no floor). `create_circle*`
  reverts `BadParams` for a `contribution` below it; a negative amount reverts
  `BadParams`. (#230)
- **Interface change.** `circle`: `max_misses` on `CircleParams` and `Circle`
  (`0` = no limit), and `misses` / `exited` on `MemberState`. When a member's
  misses reach the limit, `settle_cycle` returns the rest of their deposit after
  that cycle's slash, marks them exited, emits `circle`/`exited` with
  `(id, member, refund)` and reports a default. New error `Exited (19)`. (#229)

- `reputation`: `get_reputations(members: Vec<Address>) -> Vec<Reputation>` — batch
  view that returns reputations in the same order as the input, filling unknown
  addresses with zeroes. Capped at 50 members; exceeding the cap returns `Error::BatchTooLarge`.
- `reputation`: `is_reporter(address: Address) -> bool` — view that returns `true`
  if the address is currently an authorised reporter, `false` otherwise.
- `reputation`: `get_admin() -> Address` — view that exposes the current admin
  address. Panics `NotInitialized` before `initialize` is called.
- `reputation`: `set_reporter` now emits a `(rep, reporter)` event with data
  `(reporter, allowed)` on every allow or revoke, so security-critical reporter
  changes are observable without polling storage.
- `reputation`: new error code `Error::BatchTooLarge (5)` for oversized batches.

### Changed

- `circle`: the one-hour minimum cycle length is the public constant
  `MIN_PERIOD_SECS` instead of a literal in `create_circle`'s validation. The
  value (`3600`) and the interface are unchanged.
- `circle`: the `DataKey` enum lives in `storage.rs` instead of `types.rs`. The
  stored keys are unchanged.
- Documentation: `contracts/circle` and `contracts/reputation` each have a
  `README.md`, every error variant says which functions raise it, and the
  `circle` crate docs explain deposit and slash accounting with a worked
  example that a test runs.
- `circle`: `leave` drops the member with `first_index_of` and `remove`
  instead of rebuilding the members vector. Join order, and so payout order, is
  unchanged.

### Added

- **Interface addition (0.2.0 → 0.2.1, both crates).** `circle`:
  `remove_member(circle_id, creator, member)` lets the creator remove a member
  from an `Open` circle, refunding the member's deposit in full and keeping the
  join order (payout order) of the rest. It emits a `circle`/`remove` event with
  `(id, member)`.
- `scripts/deploy.sh` writes `deployments/<network>.json` with both contract
  ids, the admin and both wasm hashes once a deployment succeeds, and
  `scripts/verify-deployment.sh` reads the ids from it.
- Dev container (`.devcontainer/`) with Rust 1.100.0, the `wasm32v1-none`
  target, `rustfmt`, `clippy` and stellar CLI v28.1.0, for amd64 and arm64.
- `circle` tests asserting the exact signer and invocation tree (`env.auths()`)
  for `create_circle`, `join`, `leave`, `cancel` and `contribute`, and that
  `settle_cycle` consumes no authorisation.
- `circle` test pinning the settlement deadline boundary: `NotDue` at exactly
  the deadline, settles at deadline + 1.
- `circle` lifecycle tests for a minimum-size (2-member) circle and a
  zero-deposit circle where a missed contribution defaults immediately.
- `circle` tests for a future `start_at`: `settle_cycle` reverts before the
  scheduled start, an unpaid cycle settles only after `start_at + period_secs`,
  and a fully paid one settles at exactly `start_at + period_secs`.
- `circle` tests pinning the `grace_secs` boundary at `deadline`,
  `deadline + 1`, `deadline + grace_secs` and `deadline + grace_secs + 1`.
- `circle` tests running two circle instances against one `reputation`
  contract: records add up across instances, each outcome's `context` is the
  reporting circle's id, and revoking one instance leaves the other reporting.
- CI fails when `circle.wasm` or `reputation.wasm` exceeds `MAX_WASM_BYTES`
  (25 KiB), a hard ceiling above the per-contract budgets.

### Changed

- **Breaking (0.1.0 → 0.2.0, both crates).** Reputation report functions now take
  a `context: u64` circle id and their event data changed from a bare member
  address to `(member, context)`; both contracts emit a new `init` event.
  Coordinated with the `openajo-app` indexer/SDK.
- Reputation records use a long (~175 day) TTL and `get_reputation` refreshes it
  on read, so history survives long idle periods; archival/restoration is
  documented for the app (see `docs/design/reputation.md`).
- Reporter allow-list flags moved from instance to persistent storage with TTL
  extension, keeping a growing allow-list off every invocation. Existing
  deployments must re-run `set_reporter` after the upgrade (documented in
  `docs/reference/reputation.md`).

## [0.1.0] - 2026-10-06

### Added

- Rotating savings (ajo / esusu / adashe) smart contracts on Stellar Soroban:
  `contracts/circle` (full ROSCA lifecycle) and `contracts/reputation`
  (permanent cross-circle history per address).
- Permissionless `settle_cycle` crank; deposit slashing and default handling;
  reporter allow-list wiring between the two contracts.
- Contract events for `circle`/`create`, `join`, `start`, `contrib`, `slash`,
  `default`, `payout`, `complete`, `cancel` as the indexer integration surface.
- Test suite: 30 tests across `circle` and `reputation`, including
  `#[should_panic]` error paths and exact-balance assertions.

### Changed

- Upgraded the workspace to **soroban-sdk 28** (from 22) and redeployed to
  Stellar testnet (protocol 29). The upgrade pulls in `stellar-xdr`/`soroban-env-host`
  28, which fix two open GitHub advisories present in the 22 line. No change to
  contract logic, storage layout, function signatures or event shapes.
- Contracts now build through the Stellar CLI (`stellar contract build`) rather
  than plain `cargo build`; CI installs the CLI and builds with it.
- Token client `to` argument no longer takes a borrow (clippy
  `needless_borrows_for_generic_args`); the `from` argument still does.
- `Events::publish` stays (deprecated in favour of `#[contractevent]`) because
  the macro emits a different wire format that would break the indexer decoder;
  clippy `-D warnings` is satisfied with a narrow module-level allow.

### Deployments

- **soroban-sdk 28 redeploy (testnet)** — 2026-10-06:
  - `CIRCLE_CONTRACT_ID` = `CA6NVGUC5LOZPOR3B266YXCA2TKXF4SH3362S4HRS5RQU53IDIM5F7FU`
  - `REPUTATION_CONTRACT_ID` = `CD465NGKMGF2E6RGGL5DDMG3RZZFDINUR755FH3XRUZLMSQHTEBJWFD6`
  - wasm sha256: `circle` `e3fad637e375f1ddb3360bee239d3a61ce23e8d22a46daf1e592f73f7fb1efd6`,
    `reputation` `117d37f0a95925ef2405444858301016a5ffafe47266b6209a5b34f4e83c133d`
  - Verified byte-identical to this tree via `scripts/verify-deployment.sh`.
- The earlier soroban-sdk 22 deployment (`CCLVOHGH…` / `CDXPH2PY…`) is retired:
  it still exists on testnet but nothing in this project points at it any more.

### Security

- Resolved two GitHub advisories carried by `soroban-sdk` 22's transitive
  `stellar-xdr` 22 / `soroban-env-host` 22 by moving to soroban-sdk 28. Neither
  advisory reached the deployed wasm; see `SECURITY.md`.

## [0.0.1] - 2026-07-21

### Added

- Initial workspace scaffold (`Cargo.toml`, `contracts/circle`, `contracts/reputation`).
- Storage types and error enums for both contracts.
- Reputation: `initialize`, reporter management, outcome reporting with events.
- Circle: storage types, error enum, event helpers matching the indexer contract.
- Circle: full lifecycle — create, join, leave, cancel, contribute, `settle_cycle`,
  and view functions.
- Soroban test snapshots checked in.

### Changed

- First testnet deployment on soroban-sdk 22
  (`CCLVOHGH…` / `CDXPH2PY…`), later retired in 0.1.0.

[Unreleased]: https://github.com/OGRoute/openajo-contract/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/OGRoute/openajo-contract/releases/tag/v0.1.0
[0.0.1]: https://github.com/OGRoute/openajo-contract/releases/tag/v0.0.1
