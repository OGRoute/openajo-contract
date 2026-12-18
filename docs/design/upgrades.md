# Contract upgrades and admin transfer

Both `circle` and `reputation` can be upgraded in place, and both support a
two-step admin transfer. This lets an operator patch a bug without migrating
escrowed funds or permanent reputation records to a new contract id.

## Upgrade policy

Each contract exposes:

```rust
pub fn upgrade(env: Env, admin: Address, new_wasm_hash: BytesN<32>)
```

The chosen safeguards are:

- **Admin-only.** `admin.require_auth()` must pass, and `admin` must equal the
  stored admin. A non-admin call reverts with `NotAdmin` (`NotInitialized`
  before setup on `reputation`). The admin key is already trusted to change
  fees, allow-lists and corrections; upgrade uses the same authority.
- **Immediate, no timelock.** The new Wasm takes effect when the call returns
  successfully. A timelock would delay an emergency fix and require additional
  state and cranking. For high-value deployments, put the admin behind a
  multisig or an account-level timelock instead of adding one in the contract.
- **No on-chain version check.** The contract does not compare version strings.
  The admin is responsible for installing compatible code. A build can expose
  `version()` for operators to check off-chain before calling `upgrade`.
- **Audit event.** Both contracts emit an `upgrade` event containing
  `new_wasm_hash` before the executable swap. Indexers and monitors can watch
  for unexpected upgrades.

The Wasm must be uploaded to the ledger first. The function calls
`env.deployer().update_current_contract_wasm(new_wasm_hash)`; Soroban applies
the new executable only after the invocation succeeds. Storage is keyed by the
contract address, so it is kept across an upgrade.

## Storage compatibility

An upgrade replaces code, not storage. Existing `DataKey` entries, including
`Circle`, `Members`, `Member`, `GlobalConfig`, `RepV2` and reporter flags, stay
as they were. New code must:

- keep existing key and value encodings readable, or migrate them on read;
- keep the same contract address and token balances;
- extend TTLs on persistent writes as before.

If a new version changes a stored type, ship a migration path and test it with
a second Wasm before upgrading a live deployment.

## Admin transfer

Both contracts use a two-step handover:

1. The current admin calls `propose_admin(admin, new_admin)`. It requires
   `admin` auth, checks that `admin` is the stored admin, stores `new_admin` as
   `PendingAdmin` in instance storage and emits `propose_admin`.
2. `new_admin` calls `accept_admin(new_admin)`. It requires `new_admin` auth,
   checks the pending address, replaces `Admin`/`config.admin`, clears the
   pending entry and emits `accept_admin`.

A wrong or missing proposal reverts with `NotPendingAdmin`. The old admin stays
in control until acceptance, so a typo in the proposed address cannot lock the
contract. Once accepted, the old admin immediately loses admin rights.

## Operator procedure

1. Build the new Wasm and upload it:
   `stellar contract upload --wasm target/wasm32v1-none/release/<contract>.wasm --source <identity> --network <network>`
2. Check the returned Wasm hash and review the code change.
3. Call `upgrade` from the admin identity:
   `stellar contract invoke --id <contract-id> --source <admin-identity> --network <network> -- upgrade --admin <admin> --new_wasm_hash <hash>`
4. Read the `upgrade` event and verify the contract still answers views such as
   `version`, `get_config` (circle) or `get_admin` (reputation).

For `circle`, `set_reporter` wiring on `reputation` does not change during a
`circle` upgrade because the address stays the same. For a `reputation`
upgrade, check that `circle` remains on the reporter allow-list.

## Tests

Both contracts test:

- successful upgrade with a second Wasm uploaded in the test environment;
- the `upgrade` event;
- a non-admin `upgrade` panicking;
- admin-only `propose_admin`, matching `accept_admin`, and rejection of a wrong
  or missing accepter;
- `reputation` records surviving an upgrade to the second Wasm.
