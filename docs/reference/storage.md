# Storage & TTL

Soroban has three storage durations — instance, persistent, and temporary. These
contracts use instance and persistent storage, matched to how long each piece of
data must outlive the ledger's automatic expiry.

## `circle` keys

```rust
enum DataKey {
    Config,                     // instance   — GlobalConfig (admin, reputation, fees, caps)
    PendingAdmin,               // instance   — proposed next admin (two-step transfer)
    Count,                      // instance   — u32, total circles ever created
    Circle(u32),                // persistent — one Circle record
    Members(u32),               // persistent — Vec<Address> in join order
    Member(u32, Address),       // persistent — MemberState (incl. prepaid_cycles, #41)
    Paid(u32, u32, Address),    // persistent — bool, contributed for (circle, cycle, member)
    Invited(u32, Address),      // persistent — bool, creator invited this address (#38)
    EarlyBonus(u32),          // persistent — early contribution window and bonus rate (#359)
    BonusPool(Address),       // persistent — available early bonus funds per token (#359)
    PenaltyEscalation(u32),      // persistent — repeat-miss slash schedule (#358)
    DefaultStreak(u32, Address), // persistent — consecutive missed contributions (#358)
    TemplateCount,                 // instance — number of templates ever created (#360)
    Template(u32),                 // persistent — named circle parameter set (#360)
    Paused,                     // instance — bool, admin has paused new funds (#34)
}
```

**Instance** holds the two things every call needs — the config and the circle
counter. Instance storage shares the contract's own TTL, so it lives as long as
the contract is in use.

**Persistent** holds everything a circle needs to survive between transactions:
the circle itself, its member list, and each member's state. These must not
expire while a circle is live, so every write extends their TTL.

**`Paid` flags** (`Paid(circle, cycle, member)`) are persistent too (#17). They
decide whether settlement slashes a member, so an expired flag must not read as
"unpaid". They used to be temporary storage with the default TTL, which a weekly
or monthly cycle could outlive. An expired temporary entry is deleted for good,
while an expired persistent entry is only archived and can be restored.

Their TTL comes from the circle's own schedule rather than a constant:

```text
ledgers = (cycle deadline + grace_secs - now) / 5 s + TTL_EXTEND (~30 days)
```

capped at the network's maximum entry TTL. A period longer than that maximum can
still archive the flag, and the client then has to restore it before settling.
Settlement and `force_skip_cycle` delete the flags, so they do not accumulate.

## `reputation` keys

```rust
enum DataKey {
    Admin,                 // instance   — the allow-list manager
    PendingAdmin,          // instance   — proposed next admin (two-step transfer)
    RecordTtl,             // instance   — optional u32 TTL override
    Reporter(Address),     // persistent — bool, is this contract a reporter
    Rep(Address),          // persistent — legacy member record
    RepV2(Address),        // persistent — a member's permanent record
}
```

A member's `Rep` is persistent because its entire purpose is to outlive any single
circle. Reporter flags are persistent so a growing allow-list is not loaded on
every invocation; the admin stays in instance storage, where it is needed on the
admin calls. Each `set_reporter` write extends the reporter flag's TTL, and each
accepted report refreshes the flag on read.

> ⚠️ **Upgrading an existing deployment**
>
> Reporter flags previously lived in instance storage. Moving them to persistent
> storage is not an automatic migration: the admin must call
> `set_reporter(admin, reporter, true)` again for every reporter after the upgrade
> (normally only `circle`) before settlement can report. See
> [reputation](reputation.md#storage-and-upgrading-an-existing-deployment).

## TTL extension

```rust
const TTL_THRESHOLD:      u32 = 259_200;   // ~15 days at 5s ledgers
const TTL_EXTEND:         u32 = 518_400;   // ~30 days
const LONG_TTL_THRESHOLD: u32 = 2_592_000; // ~150 days
const LONG_TTL_EXTEND:    u32 = 3_024_000; // ~175 days (under the network max)
```

The pattern throughout: when a persistent (or instance) entry is touched and its
remaining TTL has dropped below its threshold, it is bumped back up to its extend
value. In plain terms — any entry used at least once a fortnight keeps itself
alive with a month of headroom. An abandoned circle that no one touches will
eventually let its entries expire, which is the correct outcome: the network
should not store dead circles forever.

Circle state uses the short window. Reputation records use the **long** window
because they must outlive the activity that produced them, and `get_reputation`
extends an existing record on read. A long TTL is still finite: an entry untouched
for ~175 days is archived (not deleted) and must be restored by the client before
reading. See
[Permanence, TTL and restoration](../design/reputation.md#permanence-ttl-and-restoration).

## Rule for contributors

**Every persistent storage write must extend TTL.** A write that does not is a
latent bug — the entry can expire mid-life and take a circle's state with it,
stranding funds. When you add a code path that writes persistent state, route it
through the existing `write_*` helpers, which handle the extension, rather than
touching storage directly.
