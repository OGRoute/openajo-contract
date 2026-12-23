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

## Signed reputation attestations (#353)

The admin configures an Ed25519 public key with `set_attestor_key(key)` and an
expiry window in seconds with `set_attestation_ttl(ttl_secs)`. The default
window is one day. `attestation_payload(member, issued_at)` returns a
domain-separated payload containing the reputation contract address, member,
current score, issue time and expiry. A trusted off-chain signer signs the
payload's XDR serialization; the contract does not and cannot generate the
signature itself.

`issue_attestation(payload, signature)` validates the signature, current score,
domain and configured expiry. It returns a `ReputationAttestation` for use by a
third-party contract. `verify_attestation(attestation) -> bool` checks the
domain, expiry and signature. Invalid payload fields return `false`; an invalid
cryptographic signature aborts the call.

## Reputation tiers (#354)

Scores map to Bronze, Silver and Gold. Default Silver and Gold thresholds are
7,000 and 9,000 basis points. The admin may set thresholds with
`set_tier_thresholds(silver, gold)`; the values must be strictly increasing and
Gold cannot exceed 10,000. `get_tier(member)` returns the current tier.
Score-changing operations emit `tier` when a member crosses a threshold.
After threshold changes, anyone can call `refresh_tier(member)` to persist and
emit changes based on the new thresholds.

## Social graph (#355)

An authorized reporter calls
`record_co_memberships(reporter, member, co_members, context)` to record a
member's circle peers. The graph is bidirectional and repeated reports for the
same reporter, context and pair do not double-count. `get_co_members(member)`
returns peer addresses in first-seen order, and
`shared_circles(member, co_member)` returns the number of shared circles.
`circle` records links as each member joins.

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

The full table, with the code each error returns and when, is in
[Errors](errors.md#reputation). A test keeps it in step with the contract.
