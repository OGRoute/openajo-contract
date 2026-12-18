# `reputation`

A permanent, cross-circle record of how each address's memberships ended. Small
by design — see [Reputation](../design/reputation.md) for the rationale.

Writes are gated by a two-check authorization: the caller must authenticate as
itself **and** be on the admin's reporter allow-list.

## Who signs each call

Each auth entry has the shape
`[signer, { function: { contract_fn { contract_address, function_name, args } }, sub_invocations: [...] }]`.
When `circle` reports outcomes, the signer is the circle contract address
itself, so contract auth satisfies `reporter.require_auth()` — it is the
allow-list check below that keeps unauthorized reporters out.

| Function | Signs with `require_auth` | Additional on-chain check |
| --- | --- | --- |
| `initialize(admin)` | nobody — open to anyone | none |
| `set_reporter(admin, reporter, allowed)` | `admin` | `admin` must equal the stored admin, else `NotAdmin` |
| `propose_admin(admin, new_admin)` | `admin` | `admin` must equal the stored admin, else `NotAdmin` |
| `accept_admin(new_admin)` | `new_admin` | `new_admin` must be the pending admin, else `NotPendingAdmin` |
| `upgrade(admin, new_wasm_hash)` | `admin` | `admin` must equal the stored admin, else `NotAdmin` |
| `report_completion(reporter, member, context)` | `reporter` | `reporter` must be allow-listed, else `NotReporter` |
| `report_default(reporter, member, context)` | `reporter` | same allow-list check |
| `get_reputation(member)` | none — read-only simulation | none |

## Admin

### `initialize(admin)`

Callable once, by anyone. Stores the admin, who manages the reporter allow-list.
Reverts `AlreadyInitialized` on a second call.

### `set_reporter(admin, reporter, allowed)`

Adds (`allowed = true`) or removes (`allowed = false`) a contract from the reporter
allow-list. Requires `admin` auth; reverts `NotAdmin` otherwise.

At deploy time this is called once to authorize the `circle` contract as a
reporter. It can be called again at any point to revoke that authorization.

### `propose_admin(admin, new_admin)`

Starts a two-step admin handover. Requires `admin` auth and `admin == stored
admin` (`NotAdmin` otherwise). Stores `new_admin` as `PendingAdmin` in instance
storage and emits `propose_admin` with `new_admin`. The stored admin does not
change until acceptance.

### `accept_admin(new_admin)`

Completes the handover. Requires `new_admin` auth and a matching pending
proposal (`NotPendingAdmin` otherwise). Stores `new_admin` as `Admin`, clears
the pending entry and emits `accept_admin` with `new_admin`. The old admin loses
access immediately.

### `upgrade(admin, new_wasm_hash)`

Replaces this contract's Wasm in place. Requires `admin` auth and
`admin == stored admin` (`NotAdmin` otherwise; `NotInitialized` before setup).
The hash must already be uploaded. Emits `upgrade` with `new_wasm_hash` and
applies the new code when the call succeeds. Persistent records stay in place.
See [upgrades](../design/upgrades.md) for the policy and operator procedure.

## Reporting (allow-listed reporters only)

### `report_completion(reporter, member, context)`

Increments `member.completed`. Requires `reporter` auth, and `reporter` must be
allow-listed — otherwise `NotReporter`. `context` is the reporting circle's id
(`0` when a reporter has no circle context); it is included in the emitted event
so the outcome can be traced to a circle.

Called by `circle` for each non-defaulted member when a circle completes.

### `report_default(reporter, member, context)`

Increments `member.defaulted`. Same authorization and `context` semantics as
above.

Called by `circle` the moment a member's deposit cannot cover a missed
contribution.

## View

### `get_reputation(member) -> Reputation`

```rust
struct Reputation {
    completed: u32,   // circles finished cleanly
    defaulted: u32,   // circles defaulted on
}
```

An address with no history returns `{ completed: 0, defaulted: 0 }` rather than
reverting, so callers never special-case an unseen member.

Reading an existing record also refreshes its long TTL. See
[Permanence, TTL and restoration](../design/reputation.md#permanence-ttl-and-restoration)
for the long window, why a read-only simulation does not persist the refresh, and
how a client restores an archived `Rep(member)` entry before reading.

## Storage and upgrading an existing deployment

`Admin` stays in instance storage. Reporter flags moved from instance to
**persistent** storage, and `Rep(Address)` uses the long TTL window. Old
instance-storage reporter entries are not migrated automatically: after upgrading
a deployed contract, the admin must re-run `set_reporter(admin, reporter, true)`
for each authorized reporter (normally just the `circle` contract) before any
settlement can report outcomes. `scripts/deploy.sh` already does this on a fresh
deployment and can be re-run with the existing contract ids to perform the
wiring after an upgrade.

## Authorization, precisely

```rust
reporter.require_auth();                        // authenticate as the reporter
let allowed = storage.get(Reporter(reporter));  // look up the allow-list
if !allowed { panic_with_error!(NotReporter); } // must be listed
```

Both checks are required and independent. A contract that is allow-listed but does
not present auth is rejected; a contract that presents auth but is not listed is
rejected. This is what lets `circle` — and only `circle` — write to a member's
permanent record. Tests: `unauthorized_reporter_panics`,
`revoked_reporter_panics`, `non_admin_set_reporter_panics`.

## Errors

| Code | Name | Meaning |
| --- | --- | --- |
| 1 | `NotInitialized` | Called before `initialize` |
| 2 | `AlreadyInitialized` | `initialize` called twice |
| 3 | `NotAdmin` | Non-admin called `set_reporter`, `upgrade`, `propose_admin` or `correct` |
| 4 | `NotReporter` | Caller is not an allow-listed reporter |
| 7 | `NotPendingAdmin` | `accept_admin` has no matching pending proposal for the caller |
