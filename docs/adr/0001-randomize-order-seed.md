# ADR 0001 — Randomize-order seed source

**Status:** Accepted  
**Date:** 2026-12-16  
**Issue:** [#271](https://github.com/OGRoute/openajo-contract/issues/271)

## Context

When `randomize_order = true` is set at circle creation, the members list is
Fisher-Yates shuffled at activation (when the last required member joins). The
shuffle uses `env.prng()`, the Soroban host's built-in PRNG.

The host PRNG is seeded deterministically from the ledger sequence number and
a per-transaction invocation counter. This means:

- **Reproducible:** anyone can re-derive the shuffle from the public ledger.
- **Unpredictable before activation:** the final member's join transaction
  determines the seed; no participant can predict the outcome before that
  transaction is included in a ledger.
- **Not a VRF:** there is no cryptographic proof tying the output to the seed.
  A validator with advance knowledge of the ledger sequence can predict the
  result, but cannot silently substitute a different output on-chain.

## Decision

Use `env.prng()` as the sole seed source for the initial order shuffle.

**Why this is acceptable for ordering fairness:**

1. The join order itself is public and deterministic. Randomizing it removes the
   first-mover advantage without introducing any new trust assumption beyond the
   existing Stellar validator set.
2. ROSCA members are pseudonymous and join voluntarily; the economic value of
   manipulating a single circle's payout order is bounded by the circle size
   and contribution, and exploiting it requires controlling a validator.
3. `env.prng()` is the only randomness source available inside a Soroban
   contract without an oracle; introducing an external oracle adds latency,
   cost and a new liveness dependency.

## Alternatives considered

### VRF proof supplied by the creator at activation

The creator could supply a verifiable random function (VRF) proof at creation
time. The contract would verify the proof on-chain and derive the seed from
the VRF output.

**Tradeoffs:**

- Requires a VRF library that compiles to `wasm32v1-none` with no-std.
  `ed25519-dalek` and `curve25519-dalek` are candidates but would substantially
  increase the contract Wasm size budget.
- The circle creator controls the VRF key; a dishonest creator can grind keys
  until they get a favorable output. This is *worse* than the host PRNG unless
  the VRF key is committed publicly before any members join.
- Adds a creation-time commitment round that complicates the UX.

**Conclusion:** defer. If a future circle size or contribution value reaches a
level where validator-based manipulation is economically rational, revisit with
a commit-reveal scheme or a Stellar random beacon oracle.

### Commit-reveal among members

Each member commits a hash of a secret at join time and reveals at activation.
The XOR (or hash) of all revealed secrets seeds the shuffle.

**Tradeoffs:**

- Requires a second transaction from every member at activation time.
- Last-revealer can abort (griefing) or choose not to reveal to bias the result.
- Substantially more complex on-chain and off-chain protocol.

**Conclusion:** not proportionate to the threat model at this stage.

## Consequences

- The shuffle is fair under the assumption that no single participant controls
  the validator that sequences the last-join transaction.
- The seed source is documented in a code comment in `lib.rs` at the shuffle
  site, pointing to this ADR.
- Tests in `test_views.rs` verify that the shuffle covers all positions across
  multiple independent activations, detecting obvious bias toward early joiners.
