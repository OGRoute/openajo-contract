//! Settlement logic for the circle contract.

use core::cmp::min;

use soroban_sdk::token;
use soroban_sdk::{panic_with_error, vec, Address, Env, Vec};

use crate::errors::Error;
use crate::types::{Circle, CircleStatus, DataKey, GlobalConfig, MemberState};
use crate::ReputationClient;

/// Whether the current cycle of an `Active` circle may be settled now: every
/// active member has paid, or the cycle deadline plus the circle's grace
/// period has passed. This is the one rule both `settle_cycle` and
/// `settle_if_due` apply.
pub fn cycle_is_due(env: &Env, circle_id: u32, circle: &Circle) -> bool {
    let cycle = circle.current_cycle;
    let deadline = circle.started_at + (cycle as u64 + 1) * circle.period_secs;
    // Missed contributions get the configured grace period before they can
    // be slashed.
    if env.ledger().timestamp() > deadline.saturating_add(circle.grace_secs) {
        return true;
    }
    // Before that, only a fully paid cycle settles.
    let members = crate::storage::read_members(env, circle_id);
    for m in members.iter() {
        let st = crate::storage::read_member(env, circle_id, &m);
        if st.is_active() && !crate::storage::is_paid(env, circle_id, cycle, &m) {
            return false;
        }
    }
    true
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
        panic_with_error!(&env, Error::BadStatus);
    }
    if !cycle_is_due(&env, circle_id, &circle) {
        panic_with_error!(&env, Error::NotDue);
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
        panic_with_error!(&env, Error::Reentrant);
    }
    env.storage().instance().set(&guard_key, &true);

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
    let mut pot: i128 = 0;
    let mut payers: Vec<Address> = vec![&env];
    let mut slashed_who: Vec<Address> = vec![&env];
    let mut slashed_amt: Vec<i128> = vec![&env];
    let mut cycle_slashed: i128 = 0;
    let mut cached_states: Vec<MemberState> = vec![&env];
    for m in members.iter() {
        let st = crate::storage::read_member(&env, circle_id, &m);
        cached_states.push_back(st);
    }
    for (idx, m) in (0_u32..).zip(members.iter()) {
        let mut st = cached_states.get(idx).unwrap();
        if !st.is_active() {
            continue;
        }
        if crate::storage::is_paid(&env, circle_id, cycle, &m) {
            pot += circle.contribution;
            payers.push_back(m.clone());
        } else {
            st.misses += 1;
            let slash = min(st.deposit_remaining, circle.contribution);
            if slash > 0 {
                st.deposit_remaining -= slash;
                pot += slash;
                circle.slashed_total += slash;
                cycle_slashed += slash;
                slashed_who.push_back(m.clone());
                slashed_amt.push_back(slash);
                crate::events::slash(&env, circle_id, &m, slash);
            }
            if slash < circle.contribution {
                st.defaulted = true;
                crate::events::defaulted(&env, circle_id, &m);
                rep.report_default(&this, &m, &(circle_id as u64));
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
                rep.report_default(&this, &m, &(circle_id as u64));
            }
            crate::storage::write_member(&env, circle_id, &m, &st);
        }
    }

    // Delete the Paid flags for this cycle; they are never read again after
    // settlement and removing them frees temporary-storage ledger entries.
    for p in payers.iter() {
        env.storage()
            .temporary()
            .remove(&DataKey::Paid(circle_id, cycle, p));
    }

    // 2) Compute keeper reward from this cycle's slashes only — never from
    //    contributions. The reward is deducted from the pot before payout.
    let slash_this_cycle = circle.slashed_total - old_slashed_total;
    let keeper_reward = (slash_this_cycle * circle.keeper_reward_bps as i128) / 10_000;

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
            // Pay keeper from slash proceeds (never from contributions).
            if keeper_reward > 0 {
                tok.transfer(&this, &keeper, &keeper_reward);
                crate::events::keeper_reward(&env, circle_id, &keeper, keeper_reward);
            }
            // Deduct protocol fee from the net pot after keeper.
            let fee = if config.fee_bps > 0 {
                (pot - keeper_reward) * config.fee_bps as i128 / 10_000
            } else {
                0
            };
            let payout_pot = pot - keeper_reward - fee;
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
            if payout_pot > 0 {
                tok.transfer(&this, &r, &payout_pot);
            }
            let mut st = crate::storage::read_member(&env, circle_id, &r);
            st.received = true;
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
        circle.status = CircleStatus::Completed;
        circle.ended_at = now;
        for m in members.iter() {
            let mut st = crate::storage::read_member(&env, circle_id, &m);
            if st.is_active() {
                if st.deposit_remaining > 0 {
                    tok.transfer(&this, &m, &st.deposit_remaining);
                    st.deposit_remaining = 0;
                    crate::storage::write_member(&env, circle_id, &m, &st);
                }
                rep.report_completion(&this, &m, &(circle_id as u64));
            }
        }
        crate::events::complete(&env, circle_id);
    } else {
        circle.current_cycle = cycle + 1;
    }
    crate::storage::write_circle(&env, circle_id, &circle);

    // ── Clear re-entrancy guard ──────────────────────────────────────────────
    env.storage().instance().remove(&guard_key);
}
