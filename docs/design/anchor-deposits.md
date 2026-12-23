# Anchor deposits

A member without a crypto wallet balance can pay a contribution in fiat through a
Stellar **anchor** ([SEP-24](https://github.com/stellar/stellar-protocol/blob/master/ecosystem/sep-0024.md)
interactive deposit, or [SEP-31](https://github.com/stellar/stellar-protocol/blob/master/ecosystem/sep-0031.md)
cross-border payment). The fiat leg happens off-chain, at the anchor. The contract's
job is narrow: let the anchor say *"this member is paying"*, then *"it arrived"*, and
credit the member only if the anchor really funds it.

## The flow

```text
member            anchor                          circle contract
  |  pays fiat      |                                    |
  |---------------->|  open_anchor_deposit(ref, 1h)      |
  |                 |----------------------------------->|  records a Pending deposit
  |                 |                                    |  (nothing held, nothing moved)
  |                 |  ... fiat settles off-chain ...    |
  |                 |  confirm_anchor_deposit(ref)       |
  |                 |----------------------------------->|  pulls one contribution
  |                 |                                    |  from the ANCHOR, credits the member
```

If the fiat never settles, the anchor does nothing, and after the timeout anyone can
call `expire_anchor_deposit`. The deposit is then `Expired` and can no longer be
confirmed.

## Why it is shaped this way

**The contract holds nothing while a deposit is pending.** Confirming *pulls* the
contribution from the anchor's own balance. So a deposit that times out needs no
refund and strands no funds; "timeout handling" is only a state change.

**Credit follows funding.** The member is credited in the same call that moves the
tokens (the same code path as `contribute_for`, with the anchor as sponsor), so there
is no state in which a member is marked paid for money that did not arrive. Every
check `contribute` makes still applies at confirmation: if the member paid another way
while the deposit was pending, confirming fails with `AlreadyPaid` and the anchor is
not charged.

**Anchors are trusted, narrowly.** The admin decides which addresses are anchors. An
anchor can only credit a member of a circle for the contribution of that circle, only
for a deposit it opened, only once, and only by paying for it. It cannot take funds
out. Removing an anchor (`set_anchor(.., false)`) stops its pending deposits from
being confirmed.

**References are unique.** `deposit_ref` is the anchor's own identifier for the fiat
transaction (for example the SHA-256 of its SEP-24 transaction id). A reference can be
opened once; a confirmed or expired one cannot be opened or confirmed again, so a
replayed confirmation pays nothing. A record that has aged out of storage (about 30
days after its last write) no longer blocks reuse, so anchors should not recycle
references.

## What the contract cannot know

It cannot see the fiat leg. Whether the member really paid the anchor, and whether
the anchor is honest about it, is the anchor's responsibility and the admin's reason
for allowing it. The contract guarantees only that a member is credited when, and only
when, tokens equal to the contribution arrive from an allowed anchor within the
timeout.

A deposit pays exactly one contribution. An anchor that wants to pay several cycles
opens one deposit per cycle.
