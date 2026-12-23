# `reputation`

A permanent record, per address, of how many savings circles a member completed
and how many they defaulted on.

A deposit only discourages default within one circle. This contract makes repeat
defaulting visible across all of them. The [`circle`](../circle/README.md)
contract writes to it when a member defaults or a circle completes, and anyone
can read it. It holds no funds.

Only contracts on the admin's reporter allow-list can report outcomes, and a
reporter must also authorize each call itself.

## Source layout

| File | Contents |
| --- | --- |
| [`src/lib.rs`](src/lib.rs) | Entry points |
| [`src/types.rs`](src/types.rs) | Storage keys (`DataKey`) and the `Reputation` record |
| [`src/events.rs`](src/events.rs) | Event emitters |
| [`src/errors.rs`](src/errors.rs) | Error codes, each with the functions that raise it |

## Entry points

"Auth" is the address that must sign.

### Admin

#### `initialize(admin)`

Sets up the instance. Works once. Auth: none.

| Parameter | Type | Description |
| --- | --- | --- |
| `admin` | `Address` | Manages the reporter allow-list and may correct records |

#### `set_reporter(admin, reporter, allowed)`

Allows or revokes a reporter. Revoking does not change past records. Auth:
`admin`.

| Parameter | Type | Description |
| --- | --- | --- |
| `admin` | `Address` | Must be the stored admin |
| `reporter` | `Address` | The contract to allow or revoke; a plain account is rejected |
| `allowed` | `bool` | `true` to allow, `false` to revoke |

#### `correct(member, completed, defaulted, reason_hash)`

Overwrites a member's counters to fix a reporting error. The timestamps are
kept, and the old and new records are emitted in an event. Auth: the stored
admin.

| Parameter | Type | Description |
| --- | --- | --- |
| `member` | `Address` | Whose record to correct |
| `completed` | `u32` | New number of completed circles |
| `defaulted` | `u32` | New number of defaults |
| `reason_hash` | `Bytes` | Reference to the justification, such as a SHA-256 of a document |

### Reporting

| Function | What it does |
| --- | --- |
| `report_completion(reporter, member, context)` | Adds one completed circle and records the time |
| `report_default(reporter, member, context)` | Adds one default and records the time |

Both take the same parameters. Auth: `reporter`.

| Parameter | Type | Description |
| --- | --- | --- |
| `reporter` | `Address` | The calling contract; must be on the allow-list |
| `member` | `Address` | Whose record to update |
| `context` | `u64` | The reporting circle's id, or `0` if there is none; only emitted in the event |

### Signed attestations

The admin configures an Ed25519 public key with `set_attestor_key` and an
expiry window in seconds with `set_attestation_ttl` (one day by default).
`attestation_payload(member, issued_at)` returns the domain-separated payload
for an off-chain trusted signer to sign. `issue_attestation(payload, signature)`
checks the signature and current score; `verify_attestation(attestation)`
lets third-party contracts check the signature and expiry. The corresponding
private key must remain off-chain because a Soroban contract cannot generate
Ed25519 signatures itself. Signatures cover the payload's XDR serialization.

### Reputation tiers

The default tiers are Bronze below 7,000 score basis points, Silver from 7,000,
and Gold from 9,000. The admin can set Silver and Gold thresholds with
`set_tier_thresholds(silver, gold)`; thresholds must be strictly increasing and
Gold cannot exceed 10,000. `get_tier(member)` returns the current tier.
Score-changing operations emit a `tier` event when a member's tier changes.
After changing thresholds, anyone can call `refresh_tier(member)` to persist
and emit any newly caused change.

### Social graph

When an allowed reporter records a circle's membership, `record_co_memberships`
adds bidirectional co-member links and increments each pair's shared-circle
count once per reporter and context. `get_co_members(member)` returns addresses
in first-seen order; `shared_circles(member, co_member)` returns the pair count.
The circle contract records each newly joined member against those already in
the open circle. Graph records use the same long TTL window and refresh on
reads and updates; archived records still require ledger restoration.

### Views

Anyone can call these.

| Function | Parameters | Returns |
| --- | --- | --- |
| `get_reputation(member) -> Reputation` | `member: Address`: whose record to read | The member's record; all zeroes if there is none |
| `get_reputations(members) -> Vec<Reputation>` | `members: Vec<Address>`: up to 50 addresses | One record per address, in the same order |
| `get_co_members(member) -> Vec<Address>` | `member: Address` | Co-members in first-seen order |
| `shared_circles(member, co_member) -> u32` | Two member addresses | Number of shared circles |
| `score(member) -> u32` | `member: Address`: whose score to read | Share of circles completed, in basis points (`0` to `10_000`); `0` if there is no history |
| `is_reporter(address) -> bool` | `address: Address`: address to check | Whether the address is an allowed reporter |
| `get_admin() -> Address` | none | The admin |
| `version() -> String` | none | The crate version of this build |

`Reputation` has the fields `completed: u32`, `defaulted: u32`,
`last_completed_at: Option<u64>` and `last_defaulted_at: Option<u64>`. The times
are Unix seconds.

## Storage layout

Keys are the variants of `DataKey` in [`src/types.rs`](src/types.rs).

| Key | Storage | Value | Purpose |
| --- | --- | --- | --- |
| `Admin` | instance | `Address` | The admin |
| `Reporter(address)` | persistent | `bool` | Whether the contract may report |
| `RepV2(address)` | persistent | `Reputation` | A member's record |
| `Rep(address)` | persistent | `ReputationV1` | Old record without timestamps; copied to `RepV2` on first read and no longer written |
| `CoMemberAt(member, index)` | persistent | `Address` | Member's ordered co-member list |
| `SharedCircles(member, co_member)` | persistent | `u32` | Pair's shared-circle count |

Writing or reading a `RepV2` entry extends its lifetime to about 175 days once
less than about 150 days remain. `Reporter` entries are extended to about 30
days when set and when an allowed reporter reports.

## Events

Topics are `("rep", <name>)`. The app's indexer decodes these shapes, so
changing one is a breaking change.

| Name | Data | Emitted when |
| --- | --- | --- |
| `init` | `admin` | The contract is initialized |
| `reporter` | `(reporter, allowed)` | A reporter is allowed or revoked |
| `complete` | `(member, context)` | A completed circle is recorded |
| `default` | `(member, context)` | A default is recorded |
| `correct` | `(member, before, after, reason_hash)` | The admin corrects a record |
| `tiers` | `(silver, gold)` | The admin changes tier thresholds |
| `tier` | `(member, previous, current, score)` | A member's tier changes |

## Known limitations

The contract is unaudited and deployed to testnet only. See
[SECURITY.md](../../SECURITY.md).

- **Records can be archived.** The network archives an entry that nobody touches
  for about 175 days. It is not lost, but must be restored before it can be
  read. A simulated read does not extend its lifetime. See
  [Permanence, TTL and restoration](../../docs/design/reputation.md#permanence-ttl-and-restoration).
- **Reporters are fully trusted.** An allowed reporter can record an outcome for
  any address. The contract does not check that the circle exists.
- **The admin is fully trusted.** The admin can overwrite any record with
  `correct`, and cannot be replaced
  ([#33](https://github.com/OGRoute/openajo-contract/issues/33)).
- **`score` is a plain ratio.** It ignores the size and age of circles, and gives
  `0` both to a new member and to one who has only defaulted. Use
  `get_reputation` to tell them apart.
- **Only totals are stored.** Individual outcomes are available from events, not
  from the contract
  ([#226](https://github.com/OGRoute/openajo-contract/issues/226)).
- **There is no upgrade function**
  ([#31](https://github.com/OGRoute/openajo-contract/issues/31)).
- **Anyone can call `initialize` first.** Deploy and initialize together, and
  check the `init` event.

## Development

```bash
cargo test -p reputation
stellar contract build
```

See [CONTRIBUTING.md](../../CONTRIBUTING.md) for the checks a change must pass.
