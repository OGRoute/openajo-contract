//! Settlement logic for the circle contract.

use core::cmp::min;
use ttl_helpers::extend_instance;

use soroban_sdk::token;
use soroban_sdk::{vec, Address, Env, Vec};

use crate::errors::{fail, Error};
use crate::storage::DataKey;
use crate::types::{Circle, CircleStatus, GlobalConfig, MemberState};
use crate::{ReputationClient, BPS_DENOMINATOR};

/// Split a settled cycle's `pot` into `(protocol_fee, keeper_reward,
/// recipient_amount)`. The three always add up to `pot`.
///
/// `slashed` is the part of `pot` that came from slashed deposits. The keeper
/// reward is a share of that part only, never of members' contributions. The
/// protocol fee is taken from what is left after the keeper reward. Both round
/// down, so any remainder stays with the recipient.
pub(crate) fn apply_fees(
    pot: i128,
    slashed: i128,
    fee_bps: u32,
    keeper_bps: u32,
) -> (i128, i128, i128) {
    let keeper_reward = slashed * keeper_bps as i128 / BPS_DENOMINATOR as i128;
    let after_keeper = pot - keeper_reward;
    let protocol_fee = after_keeper * fee_bps as i128 / BPS_DENOMINATOR as i128;
    (protocol_fee, keeper_reward, after_keeper - protocol_fee)
}

/// When `cycle` of `circle` ends: `started_at + (cycle + 1) * period_secs`,
/// checked. A period large enough to overflow `u64` fails with
/// `Error::Overflow` instead of an unstructured arithmetic panic.
pub fn cycle_deadline(env: &Env, circle_id: u32, circle: &Circle, cycle: u32) -> u64 {
    (u64::from(cycle) + 1)
        .checked_mul(circle.period_secs)
        .and_then(|span| circle.started_at.checked_add(span))
        .unwrap_or_else(|| {
            fail(
                env,
                Error::Overflow,
                "cycle_deadline",
                Some(circle_id),
                None,
            )
        })
}

/// Whether the current cycle of an `Active` circle may be settled now: every
/// active member has paid, or the cycle deadline plus the circle's grace
/// period has passed. This is the one rule both `settle_cycle` and
/// `settle_if_due` apply.
pub fn cycle_is_due(env: &Env, circle_id: u32, circle: &Circle) -> bool {
    let cycle = circle.current_cycle;
    let deadline = cycle_deadline(env, circle_id, circle, cycle);
    // Missed contributions get the configured grace period before they can
    // be slashed.
    if env.ledger().timestamp() > deadline.saturating_add(circle.grace_secs) {
        return true;
    }
    // Before that, only a fully paid cycle settles.
    let members = crate::storage::read_members(env, circle_id);
    for m in members.iter() {
        let st = crate::storage::read_member(env, circle_id, &m);
        if st.is_active() && !crate::storage::is_paid_or_prepaid(env, circle_id, cycle, &m, &st) {
            return false;
        }
    }
    true
}

/// Apply one prepaid cycle to `cycle` for every active member who holds a
/// prepaid balance and has not paid it yet (#41): decrement their
/// `prepaid_cycles` and mark them paid for the cycle, exactly as if they
/// had contributed inside its window. Called when settlement (or a forced
/// skip) advances a circle into a new current cycle, so views like
/// `has_paid`/`get_unpaid` already reflect the prepayment at the top of
/// the new cycle. The tokens were escrowed by `prepay_contribution`;
/// nothing moves here.
fn apply_prepaid_for_cycle(
    env: &Env,
    circle_id: u32,
    circle: &Circle,
    members: &Vec<Address>,
    cycle: u32,
) {
    for m in members.iter() {
        let mut st = crate::storage::read_member(env, circle_id, &m);
        if st.is_active()
            && st.prepaid_cycles > 0
            && !crate::storage::is_paid(env, circle_id, cycle, &m)
        {
            st.prepaid_cycles -= 1;
            crate::storage::write_member(env, circle_id, &m, &st);
            crate::storage::write_paid(env, circle_id, cycle, &m, circle);
        }
    }
}

/// Refund every member's unconsumed prepaid balance
/// (`prepaid_cycles * contribution`, #41) and zero it. Called when a
/// circle completes — normally or via `force_skip_cycle` finishing it — so
/// cycles a member prepaid for that the shortened rotation never reaches
/// do not strand funds in the contract. Deposit refunds and reputation
/// reporting stay with the callers; this only settles the prepaid escrow,
/// for every member regardless of status (a defaulted or exited member
/// holds no prepaid balance by construction, but refunding unconditionally
/// keeps the invariant "completed circle ⇒ contract empty" structural
/// rather than incidental).
fn refund_prepaid(
    env: &Env,
    circle_id: u32,
    circle: &Circle,
    members: &Vec<Address>,
    tok: &token::Client,
    this: &Address,
) {
    for m in members.iter() {
        let mut st = crate::storage::read_member(env, circle_id, &m);
        if st.prepaid_cycles > 0 {
            let amount = circle.contribution * st.prepaid_cycles as i128;
            st.prepaid_cycles = 0;
            crate::storage::write_member(env, circle_id, &m, &st);
            if amount > 0 {
                tok.transfer(this, &m, &amount);
                crate::events::prepaid_refunded(env, circle_id, &m, amount);
            }
        }
    }
}

fn bps_amount(amount: i128, bps: u32) -> i128 {
    let denominator = BPS_DENOMINATOR as i128;
    (amount / denominator) * bps as i128 + (amount % denominator) * bps as i128 / denominator
}

fn renewal_members(
    env: &Env,
    circle_id: u32,
    circle: &Circle,
    members: &Vec<Address>,
) -> Option<Vec<Address>> {
    if !crate::storage::auto_renew(env, circle_id) {
        return None;
    }
    let mut candidates = Vec::new(env);
    for member in members.iter() {
        let state = crate::storage::read_member(env, circle_id, &member);
        if state.is_active() && !crate::storage::renewal_opted_out(env, circle_id, &member) {
            if state.deposit_remaining != circle.deposit {
                return None;
            }
            candidates.push_back(member);
        }
    }
    if candidates.len() >= 2 {
        Some(candidates)
    } else {
        None
    }
}

fn finish_circle(
    env: &Env,
    circle_id: u32,
    circle: &mut Circle,
    members: &Vec<Address>,
    tok: &token::Client,
    this: &Address,
    now: u64,
    reputation: &Address,
) {
    let renewal_members = renewal_members(env, circle_id, circle, members);
    circle.status = CircleStatus::Completed;
    circle.ended_at = now;
    let rep = ReputationClient::new(env, reputation);
    let mut completion_reports: Vec<Address> = Vec::new(env);
    for member in members.iter() {
        let mut state = crate::storage::read_member(env, circle_id, &member);
        if state.is_active() {
            let renews = renewal_members
                .as_ref()
                .is_some_and(|candidates| candidates.first_index_of(&member).is_some());
            if renews {
                // The deposit rolls into the successor circle, so it is not
                // refunded here.
                state.deposit_remaining = 0;
                crate::storage::write_member(env, circle_id, &member, &state);
            } else if state.deposit_remaining > 0 {
                let amount = state.deposit_remaining;
                tok.transfer(this, &member, &amount);
                state.deposit_remaining = 0;
                crate::storage::write_member(env, circle_id, &member, &state);
                crate::events::refund(env, circle_id, &member, amount);
            }
            completion_reports.push_back(member.clone());
        }
    }
    // #41: refund prepaid cycles the shortened rotation never reached.
    refund_prepaid(env, circle_id, circle, members, tok, this);
    // #225: one cross-contract call for the whole circle's completions.
    report_completions(env, &rep, this, &completion_reports, circle_id);
    crate::events::complete(env, circle_id);
    crate::metrics::circle_completed(env);

    if let Some(next_members) = renewal_members {
        let next_id = crate::create_renewed_circle(env, circle_id, circle, &next_members);
        crate::events::recurred(env, circle_id, next_id);
    }
}

/// Settle a due cycle, optionally rewarding `keeper` from slashed funds.
///
/// `keeper` is any address the caller supplies; if the circle's
/// `keeper_reward_bps` is non-zero and there are slashes this cycle, `keeper`
/// receives that fraction of the slashed amount before the pot is paid out.
/// No auth is required from `keeper`.
///
/// Panics `BadStatus` unless the circle is `Active`, and `NotDue` unless
/// [`cycle_is_due`].
pub fn settle_cycle(env: Env, circle_id: u32, keeper: Address) {
    let circle = crate::storage::read_circle(&env, circle_id);
    if circle.status != CircleStatus::Active {
        fail(
            &env,
            Error::BadStatus,
            "settle_cycle",
            Some(circle_id),
            None,
        );
    }
    if !cycle_is_due(&env, circle_id, &circle) {
        fail(&env, Error::NotDue, "settle_cycle", Some(circle_id), None);
    }
    settle_due_cycle(env, circle_id, circle, keeper);
}

/// Settle the current cycle of an `Active` circle `auto_settle` opted into,
/// if it is due. Returns `false`, changing nothing, when the circle is not
/// `Active`, has `auto_settle = false`, or the cycle is not yet due.
/// Otherwise settles exactly as [`settle_cycle`], with the same events, and
/// returns `true`.
pub fn settle_if_due(env: Env, circle_id: u32, keeper: Address) -> bool {
    let circle = crate::storage::read_circle(&env, circle_id);
    if circle.status != CircleStatus::Active
        || !circle.auto_settle
        || !cycle_is_due(&env, circle_id, &circle)
    {
        return false;
    }
    settle_due_cycle(env, circle_id, circle, keeper);
    true
}

/// The settlement itself. The caller has checked the circle is `Active` and
/// [`cycle_is_due`].
fn settle_due_cycle(env: Env, circle_id: u32, mut circle: Circle, keeper: Address) {
    // ── Re-entrancy guard (#256) ─────────────────────────────────────────────
    // Prevent a malicious token contract from calling back into settle_cycle
    // during a transfer. We use instance storage so the flag is shared across
    // all entry points of this contract.
    let guard_key = DataKey::Settling(circle_id);
    if env.storage().instance().has(&guard_key) {
        fail(
            &env,
            Error::Reentrant,
            "settle_due_cycle",
            Some(circle_id),
            None,
        );
    }
    env.storage().instance().set(&guard_key, &true);
    extend_instance(&env);

    let members = crate::storage::read_members(&env, circle_id);
    let cycle = circle.current_cycle;
    let now = env.ledger().timestamp();

    let config: GlobalConfig = crate::storage::read_config(&env);
    let tok = token::Client::new(&env, &circle.token);
    let rep = ReputationClient::new(&env, &config.reputation);
    let this = env.current_contract_address();

    // 1) Collect the pot: contributions already escrowed by payers, plus
    //    slashes from active members who missed. Track slashed_total before
    //    this cycle so we can compute the keeper's share.
    //
    // Batch-load all MemberState entries in one pass (#255) so the pot loop
    // below does not round-trip to storage for each member.
    let old_slashed_total = circle.slashed_total;
    // #224: contributions escrowed for a force-skipped cycle were kept in
    // the contract instead of being paid out; they join this cycle's pot
    // (and are cleared below once this settlement has distributed them).
    let carried_pot = circle.carried_pot;
    let mut pot: i128 = carried_pot;
    let mut payers: Vec<Address> = vec![&env];
    let mut slashed_who: Vec<Address> = vec![&env];
    let mut slashed_amt: Vec<i128> = vec![&env];
    let mut cycle_slashed: i128 = 0;
    // #225: members who defaulted or were exited this cycle, reported in one call.
    let mut default_reports: Vec<Address> = vec![&env];
    let penalty_escalation = crate::storage::read_penalty_escalation(&env, circle_id);
    let mut cached_states: Vec<MemberState> = vec![&env];
    for m in members.iter() {
        let st = crate::storage::read_member(&env, circle_id, &m);
        cached_states.push_back(st);
    }
    for (idx, m) in (0_u32..).zip(members.iter()) {
        let mut st = cached_states.get(idx).unwrap_or_else(|| {
            fail(
                &env,
                Error::NotMember,
                "settle_due_cycle",
                Some(circle_id),
                Some(&m),
            )
        });
        if !st.is_active() {
            continue;
        }
        if crate::storage::is_paid(&env, circle_id, cycle, &m) {
            pot += circle.contribution;
            payers.push_back(m.clone());
        } else if st.prepaid_cycles > 0 {
            // Safety net for #41: prepaid cycles are normally applied (and
            // their Paid flag set) when their cycle becomes current, so an
            // unapplied balance reaching settlement should not happen. If
            // it does, consume one here rather than slashing a member who
            // already funded the cycle.
            st.prepaid_cycles -= 1;
            crate::storage::write_member(&env, circle_id, &m, &st);
            pot += circle.contribution;
            payers.push_back(m.clone());
        } else {
            st.misses += 1;
            let slash_target = if let Some(schedule) = &penalty_escalation {
                let streak =
                    crate::storage::read_default_streak(&env, circle_id, &m).saturating_add(1);
                crate::storage::write_default_streak(&env, circle_id, &m, streak);
                let rate = (u64::from(schedule.base_bps)
                    + u64::from(schedule.step_bps).saturating_mul(u64::from(streak - 1)))
                .min(u64::from(schedule.cap_bps)) as u32;
                bps_amount(circle.contribution, rate)
            } else {
                // #227: slash the configured fraction of the missed
                // contribution (MAX_SLASH_BPS by default = the whole amount).
                bps_amount(circle.contribution, circle.slash_bps)
            };
            let slash = min(st.deposit_remaining, slash_target);
            if slash > 0 {
                st.deposit_remaining -= slash;
                pot += slash;
                circle.slashed_total += slash;
                cycle_slashed += slash;
                slashed_who.push_back(m.clone());
                slashed_amt.push_back(slash);
                crate::events::slash(&env, circle_id, &m, slash);
            }
            if slash < slash_target {
                st.defaulted = true;
                crate::events::defaulted(&env, circle_id, &m);
                default_reports.push_back(m.clone());
                let mut stats = crate::storage::read_member_stats(&env, &m);
                stats.circles_defaulted += 1;
                crate::storage::write_member_stats(&env, &m, &stats);
            } else if circle.max_misses > 0 && st.misses >= circle.max_misses {
                // Reached the circle's miss limit with deposit left: exit the
                // member after this cycle's slash and return the rest of the
                // deposit. The misses are still reported, so the limit is not
                // a way around reputation.
                let refund = st.deposit_remaining;
                if refund > 0 {
                    tok.transfer(&this, &m, &refund);
                    st.deposit_remaining = 0;
                }
                st.exited = true;
                crate::events::exited(&env, circle_id, &m, refund);
                default_reports.push_back(m.clone());
                let mut stats = crate::storage::read_member_stats(&env, &m);
                stats.circles_defaulted += 1;
                crate::storage::write_member_stats(&env, &m, &stats);
            }
            crate::storage::write_member(&env, circle_id, &m, &st);
        }
    }

    // #225: report every default this cycle produced in one call.
    report_defaults(&env, &rep, &this, &default_reports, circle_id);

    // Delete the Paid flags for this cycle; they are never read again after
    // settlement and removing them frees ledger entries.
    for p in payers.iter() {
        crate::storage::remove_paid(&env, circle_id, cycle, &p);
    }

    // 2) This cycle's slashes: the only part of the pot the keeper reward may
    //    come from (see `apply_fees`).
    let slash_this_cycle = circle.slashed_total - old_slashed_total;

    // 3) Find the first recipient in payout order: custom order if set,
    //    otherwise join order (the members list). The protocol fee is
    //    deducted from the recipient's payout (not fallback redistribution).
    let custom_order = crate::storage::read_payout_order(&env, circle_id);
    let order: &Vec<Address> = custom_order.as_ref().unwrap_or(&members);
    let mut recipient: Option<Address> = None;
    for m in order.iter() {
        let st = crate::storage::read_member(&env, circle_id, &m);
        if !st.received && st.is_active() {
            recipient = Some(m);
            break;
        }
    }
    let settle_recipient = recipient.clone();
    match recipient {
        Some(r) => {
            let (fee, keeper_reward, payout_pot) = apply_fees(
                pot,
                slash_this_cycle,
                config.fee_bps,
                circle.keeper_reward_bps,
            );
            // Pay keeper from slash proceeds (never from contributions).
            if keeper_reward > 0 {
                tok.transfer(&this, &keeper, &keeper_reward);
                crate::events::keeper_reward(&env, circle_id, &keeper, keeper_reward);
            }
            if fee > 0 {
                tok.transfer(&this, &config.fee_recipient, &fee);
                // #261: accumulate the cumulative protocol fee counter.
                let total: i128 = env
                    .storage()
                    .instance()
                    .get(&DataKey::TotalFees)
                    .unwrap_or(0);
                env.storage()
                    .instance()
                    .set(&DataKey::TotalFees, &(total + fee));
            }
            // #272: referral bonus — a fraction of the recipient's net payout
            // is redirected to the referrer who brought them in, when the admin
            // has set a non-zero referral rate. It comes out of the recipient's
            // share, so the total distributed is unchanged.
            let mut st = crate::storage::read_member(&env, circle_id, &r);
            let referral_amount = if config.referral_bps > 0 {
                if let Some(referrer) = st.referrer.clone() {
                    let amt =
                        payout_pot * config.referral_bps as i128 / crate::BPS_DENOMINATOR as i128;
                    if amt > 0 {
                        tok.transfer(&this, &referrer, &amt);
                        crate::events::referral(&env, circle_id, &referrer, amt);
                    }
                    amt
                } else {
                    0
                }
            } else {
                0
            };
            let payout_pot = payout_pot - referral_amount;
            if payout_pot > 0 {
                tok.transfer(&this, &r, &payout_pot);
            }
            st.received = true;
            // #227: the post-payout lock runs from here.
            st.received_at = now;
            crate::storage::write_member(&env, circle_id, &r, &st);
            crate::events::payout(&env, circle_id, &r, payout_pot, cycle, fee);
        }
        None => {
            // Edge: this settlement's defaults eliminated every remaining
            // unpaid member. Return contributions to payers and split the
            // slashed amount equally among them (remainder to the first),
            // so no funds strand in the contract. Keeper receives nothing
            // when there is no recipient.
            let n = payers.len();
            if n > 0 {
                // `pot` includes any carried-over skipped pot (#224), so
                // `slash_total` here is slashes plus carried funds, split
                // among the payers together with their contributions.
                let slash_total = pot - circle.contribution * (n as i128);
                let share = slash_total / (n as i128);
                let remainder = slash_total - share * (n as i128);
                for (i, p) in (0_u32..).zip(payers.iter()) {
                    let mut amount = circle.contribution + share;
                    if i == 0 {
                        amount += remainder;
                    }
                    if amount > 0 {
                        tok.transfer(&this, &p, &amount);
                        crate::events::refund(&env, circle_id, &p, amount);
                    }
                }
            } else {
                // Nobody paid, so there is no one to compensate: return each
                // slash to the member it was taken from instead of leaving
                // it stranded in the contract.
                for (i, w) in (0_u32..).zip(slashed_who.iter()) {
                    let amount = slashed_amt.get_unchecked(i);
                    if amount > 0 {
                        tok.transfer(&this, &w, &amount);
                    }
                }
                // A pot carried over from a force-skipped cycle (#224) is
                // split equally among the slashed members here. With no
                // slashes either (e.g. a zero-deposit circle whose members
                // all just defaulted), the skipped cycle's payers are not
                // tracked, so fall back to splitting among all members —
                // the same fallback `force_skip_cycle` uses — rather than
                // stranding the carried pot in a Completed circle (#237).
                let n_slashed = slashed_who.len();
                if carried_pot > 0 {
                    let targets: &Vec<Address> = if n_slashed > 0 {
                        &slashed_who
                    } else {
                        &members
                    };
                    let n_targets = targets.len();
                    let share = carried_pot / (n_targets as i128);
                    let remainder = carried_pot - share * (n_targets as i128);
                    for (i, w) in (0_u32..).zip(targets.iter()) {
                        let mut amount = share;
                        if i == 0 {
                            amount += remainder;
                        }
                        if amount > 0 {
                            tok.transfer(&this, &w, &amount);
                        }
                    }
                }
            }
        }
    }

    // Emit a single summary event for the settled cycle.
    crate::events::settle(
        &env,
        circle_id,
        cycle,
        &payers,
        cycle_slashed,
        settle_recipient,
    );

    // Record settlement timestamp for dispute window (only when window is enabled).
    if circle.dispute_window_secs > 0 {
        env.storage()
            .temporary()
            .set(&DataKey::SettledAt(circle_id, cycle), &now);
    }

    // 4) Complete when no active member is still owed a payout; otherwise
    //    advance the cycle.
    let mut done = true;
    for m in members.iter() {
        let st = crate::storage::read_member(&env, circle_id, &m);
        if st.is_active() && !st.received {
            done = false;
            break;
        }
    }
    if done {
        // #272: bump lifetime completion stats for every member who finished
        // the rotation, mirroring the batched completion reports below.
        for m in members.iter() {
            let st = crate::storage::read_member(&env, circle_id, &m);
            if st.is_active() {
                let mut stats = crate::storage::read_member_stats(&env, &m);
                stats.circles_completed += 1;
                crate::storage::write_member_stats(&env, &m, &stats);
            }
        }
        finish_circle(
            &env,
            circle_id,
            &mut circle,
            &members,
            &tok,
            &this,
            now,
            &config.reputation,
        );
    } else {
        circle.current_cycle = cycle + 1;
        // #41: the new current cycle starts with prepaid balances applied.
        apply_prepaid_for_cycle(&env, circle_id, &circle, &members, cycle + 1);
    }
    // The carried-over pot was folded into this settlement's pot above and
    // distributed (to the recipient, or refunded/split in the no-recipient
    // edge), so it must not be paid again next cycle (#224).
    circle.carried_pot = 0;
    crate::storage::write_circle(&env, circle_id, &circle);
    // The next cycle may be longer than a write's default lifetime (#23).
    if circle.status == CircleStatus::Active {
        crate::storage::bump_cycle(&env, circle_id, &circle, &members);
    }
    // #345: count this settlement and, on the configured interval, emit the
    // metrics snapshot (after the circle's final state for this cycle).
    crate::metrics::settlement_processed(&env, &circle.token);

    // ── Clear re-entrancy guard ──────────────────────────────────────────────
    env.storage().instance().remove(&guard_key);
}

/// Emergency admin override (#224): skip the current cycle entirely.
///
/// Callable only by the configured admin, only on an `Active` circle, and
/// only strictly before the current cycle's deadline — the timelock that
/// keeps the override inside the window where no member yet has a
/// grace-period right to be slashed or settled against. At or after the
/// deadline this panics `BadStatus`, as it does for any non-`Active`
/// circle (including `Completed`).
///
/// Effects: contributions already escrowed for the skipped cycle stay in
/// the contract and are added to `carried_pot`, so the next settled cycle
/// pays them out on top of its own pot; the cycle's `Paid` flags are
/// cleared so payers contribute afresh next cycle; no member is slashed
/// or gets a miss for the skipped cycle; and the member who would have
/// received this cycle (custom payout order if set, otherwise join
/// order) forfeits the turn (`received = true`) — they stay in the circle
/// and keep contributing, but are not paid for the skipped cycle. If that
/// was the last member still owed a payout, the circle completes instead:
/// the carried pot is split among this cycle's payers (falling back to all
/// members when nobody paid this cycle) and deposits are returned.
///
/// Emits `CycleSkipped` (and `complete` when the skip finishes the circle).
pub fn force_skip_cycle(env: Env, circle_id: u32) {
    let config: GlobalConfig = crate::storage::read_config(&env);
    config.admin.require_auth();
    extend_instance(&env);

    let mut circle = crate::storage::read_circle(&env, circle_id);
    if circle.status != CircleStatus::Active {
        fail(
            &env,
            Error::BadStatus,
            "force_skip_cycle",
            Some(circle_id),
            None,
        );
    }
    let now = env.ledger().timestamp();
    let cycle = circle.current_cycle;
    let deadline = cycle_deadline(&env, circle_id, &circle, cycle);
    if now >= deadline {
        fail(
            &env,
            Error::BadStatus,
            "force_skip_cycle",
            Some(circle_id),
            None,
        );
    }

    let members = crate::storage::read_members(&env, circle_id);
    let tok = token::Client::new(&env, &circle.token);
    let this = env.current_contract_address();

    // Escrowed contributions for this cycle roll into the next cycle's pot
    // via `carried_pot`; clear the Paid flags so the same members can
    // contribute again next cycle. Unpaid members simply do not pay for
    // the skipped cycle — no slash, no miss.
    let mut payers: Vec<Address> = vec![&env];
    let mut collected: i128 = 0;
    for m in members.iter() {
        let mut st = crate::storage::read_member(&env, circle_id, &m);
        if st.is_active() && crate::storage::is_paid(&env, circle_id, cycle, &m) {
            payers.push_back(m.clone());
            collected += circle.contribution;
            crate::storage::remove_paid(&env, circle_id, cycle, &m);
        } else if st.is_active() && st.prepaid_cycles > 0 {
            // #41 safety net, mirroring settlement: an unapplied prepaid
            // balance funds the skipped cycle and joins the carried pot
            // instead of being left to fund a later cycle twice.
            st.prepaid_cycles -= 1;
            crate::storage::write_member(&env, circle_id, &m, &st);
            payers.push_back(m.clone());
            collected += circle.contribution;
        }
    }
    let carried_pot = circle.carried_pot + collected;
    circle.carried_pot = carried_pot;

    // The skipped recipient forfeits this turn.
    let custom_order = crate::storage::read_payout_order(&env, circle_id);
    let order: &Vec<Address> = custom_order.as_ref().unwrap_or(&members);
    let mut skipped_recipient: Option<Address> = None;
    for m in order.iter() {
        let st = crate::storage::read_member(&env, circle_id, &m);
        if st.is_active() && !st.received {
            skipped_recipient = Some(m.clone());
            break;
        }
    }
    if let Some(r) = &skipped_recipient {
        let mut st = crate::storage::read_member(&env, circle_id, r);
        st.received = true;
        // #227: a forfeited turn consumes the member's place in the rotation
        // just like a payout does, so the post-payout lock runs from here too.
        st.received_at = now;
        crate::storage::write_member(&env, circle_id, r, &st);
    }

    crate::events::cycle_skipped(&env, circle_id, cycle, carried_pot, &skipped_recipient);

    // If the forfeited turn was the last one owed, the circle is finished:
    // refund the carried pot to this cycle's payers and return deposits,
    // mirroring the completion path in settlement, so nothing strands.
    let mut remaining = false;
    for m in members.iter() {
        let st = crate::storage::read_member(&env, circle_id, &m);
        if st.is_active() && !st.received {
            remaining = true;
            break;
        }
    }

    if skipped_recipient.is_some() && !remaining {
        let distribute_to: &Vec<Address> = if payers.is_empty() { &members } else { &payers };
        let n = distribute_to.len();
        if carried_pot > 0 && n > 0 {
            let share = carried_pot / (n as i128);
            let remainder = carried_pot - share * (n as i128);
            for (i, p) in (0_u32..).zip(distribute_to.iter()) {
                let mut amount = share;
                if i == 0 {
                    amount += remainder;
                }
                if amount > 0 {
                    tok.transfer(&this, &p, &amount);
                }
            }
        }
        circle.carried_pot = 0;
        // #272: bump lifetime completion stats for every member who finished
        // the rotation, mirroring the batched completion reports below.
        for m in members.iter() {
            let st = crate::storage::read_member(&env, circle_id, &m);
            if st.is_active() {
                let mut stats = crate::storage::read_member_stats(&env, &m);
                stats.circles_completed += 1;
                crate::storage::write_member_stats(&env, &m, &stats);
            }
        }
        finish_circle(
            &env,
            circle_id,
            &mut circle,
            &members,
            &tok,
            &this,
            now,
            &config.reputation,
        );
    } else {
        circle.current_cycle = cycle + 1;
        // #41: the new current cycle starts with prepaid balances applied.
        apply_prepaid_for_cycle(&env, circle_id, &circle, &members, cycle + 1);
    }
    crate::storage::write_circle(&env, circle_id, &circle);
    // The next cycle may be longer than a write's default lifetime (#23).
    if circle.status == CircleStatus::Active {
        crate::storage::bump_cycle(&env, circle_id, &circle, &members);
    }
}

/// Emit a `report_failed` event for every member in `members` (#20): the
/// reputation call did not go through, but the funds have already moved.
fn publish_report_failures(env: &Env, circle_id: u32, members: &Vec<Address>, was_default: bool) {
    for m in members.iter() {
        crate::events::report_failed(env, circle_id, &m, was_default);
    }
}

/// Report `members` to the `reputation` contract as completions, using the
/// batch entry point when there is more than one (#225).
///
/// One member still goes through the single entry point: the batch call would
/// carry a `Vec` for no benefit. An empty list reports nothing.
///
/// #20: reporting is best effort. Settlement has already moved money, so a
/// revoked reporter or a broken reputation contract must not revert it: a
/// failure publishes `report_failed` for each member instead, and the
/// reputation admin can repair the record with `correct`.
fn report_completions(
    env: &Env,
    rep: &ReputationClient,
    reporter: &Address,
    members: &Vec<Address>,
    circle_id: u32,
) {
    let context = circle_id as u64;
    let ok = match members.len() {
        0 => return,
        1 => rep
            .try_report_completion(reporter, &members.get_unchecked(0), &context)
            .is_ok(),
        _ => rep
            .try_batch_report_completion(reporter, members, &context)
            .is_ok(),
    };
    if !ok {
        publish_report_failures(env, circle_id, members, false);
    }
}

/// Report `members` to the `reputation` contract as defaults, using the batch
/// entry point when there is more than one (#225). Best effort, like
/// [`report_completions`].
fn report_defaults(
    env: &Env,
    rep: &ReputationClient,
    reporter: &Address,
    members: &Vec<Address>,
    circle_id: u32,
) {
    let context = circle_id as u64;
    let ok = match members.len() {
        0 => return,
        1 => rep
            .try_report_default(reporter, &members.get_unchecked(0), &context)
            .is_ok(),
        _ => rep
            .try_batch_report_default(reporter, members, &context)
            .is_ok(),
    };
    if !ok {
        publish_report_failures(env, circle_id, members, true);
    }
}
