# OpenAjo incident response

The duty operator opens a private incident log with UTC time, network,
contract IDs, failing transaction, last good ledger and next deadline.
Contact the deployment owner and keeper operator from the release record.
Escalate custody risks immediately to the admin signers and security lead
through the repository's [private advisory channel](../SECURITY.md).
Use the cooperative lead for member updates. Never share private keys or
personal details publicly. Record owners and the next update time.

## 1. Stuck settlement

1. Read `get_circle`, `cycle_deadline`, `is_due` and the latest events.
   Confirm the active cycle, grace period and any prior payout.
2. Check keeper fees, RPC health, expired storage, contract balances and
   reporter authorization. Simulate `settle_cycle` for the current cycle.
3. Have one keeper submit only after a successful simulation. Check the
   transaction and next cycle before retrying. Escalate failed simulations
   to the contract maintainer. Never force-skip as a routine retry.

## 2. Unexpected pause

1. Compare `is_paused` with the admin event and approved change record.
2. Warn members and list upcoming deadlines immediately. A pause blocks
   contributions while settlements can still cause defaults.
3. If authorized and safe, the admin signs `set_paused(false)`. Verify
   the state and simulate a contribution. For an unknown signer use step 3 below.

## 3. Suspected admin compromise

1. Stop automated signing, isolate the affected host and alert other signers
   out of band. Preserve the authorization trail without copying secrets.
2. Have the account owners review signers, thresholds, reporter changes,
   fee recipients and pause state. Use the approved recovery quorum to
   replace compromised account signers where possible.
3. If control cannot be recovered, disable new app traffic and escalate to
   security for a replacement deployment. A redeploy cannot recover old funds.

## 4. Token transfer or balance mismatch

1. Halt new deposits through affected clients. Reconcile token ID, smallest
   units, trustline state, deposits, fees, stake and slash transfers.
2. Compare token balance reads and transaction events on two RPCs. Do not
   resend a payment based on a client timeout.
3. Escalate discrepancies to treasury and security. Resume only after
   independent sign-off on exact balances and a successful simulation.

## 5. Reputation report or slash failure

1. Check `is_reporter`, `reputation_view`, token authorization and the
   treasury trustline against the deployment record.
2. Confirm whether settlement reverted. Restore the approved reporter link
   only with admin authorization. Fix the underlying token restriction first.
3. Simulate and retry once. Verify counters, stake, treasury and cycle
   events. Escalate duplicate reports to the admin. Counter corrections
   cannot reverse transfers.

Close only after independent verification, member notification and an
incident review with follow-up owners and deadlines.
