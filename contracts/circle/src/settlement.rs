//! Settlement logic for the circle contract.

use core::cmp::min;

use soroban_sdk::token;
use soroban_sdk::{panic_with_error, vec, Address, Env, Vec};

use crate::errors::Error;
use crate::types::{CircleStatus, DataKey, GlobalConfig, MemberState};
use crate::ReputationClient;

/// Settle a due cycle, optionally rewarding `keeper` from slashed funds.
///
/// `keeper` is any address the caller supplies; if the circle's
/// `keeper_reward_bps` is non-zero and there are slashes this cycle, `keeper`
/// receives that fraction of the slashed amount before the pot is paid out.
/// No auth is required from `keeper`.
pub fn settle_cycle(env: Env, circle_id: u32, keeper: Address) {
    // ── Re-entrancy guard (issue #256) ──────────────────────────────────────
    // Set the guard before any state reads that inform transfers; clear it at
    // every exit path.  Instance-storage reads are atomic per-invocation so a
    // re-entrant call from a token hook sees the flag already set.
    let guard_key = DataKey::Settling(circle_id);
    if env
        .storage()
        .instance()
        .get::<DataKey, bool>(&guard_key)
        .unwrap_or(false)
    {
        panic_with_error!(&env, Error::BadStatus);
    }
    env.storage().instance().set(&guard_key, &true);

    let mut circle = crate::storage::read_circle(&env, circle_id);
    if circle.status != CircleStatus::Active {
        env.storage().instance().remove(&guard_key);
        panic_with_error!(&env, Error::BadStatus);
    }
    let members = crate::storage::read_members(&env, circle_id);
    let cycle = circle.current_cycle;
    let now = env.ledger().timestamp();
    let deadline = circle.started_at + (cycle as u64 + 1) * circle.period_secs;

    // ── Batch member-state load (issue #255) ─────────────────────────────────
    // Load every MemberState once, determine all_paid in the same pass, and
    // reuse the cached states for the rest of the function instead of issuing
    // per-member storage reads in each subsequent loop.
    let mut cached_states: Vec<MemberState> = vec![&env];
    let mut all_paid = true;
    for m in members.iter() {
        let st = crate::storage::read_member(&env, circle_id, &m);
        if !st.defaulted && !crate::storage::is_paid(&env, circle_id, cycle, &m) {
            all_paid = false;
        }
        cached_states.push_back(st);
    }

    crate::validation::validate_cycle_due(
        all_paid,
        now,
        deadline.saturating_add(circle.grace_secs),
        &env,
    );

    let config: GlobalConfig = crate::storage::read_config(&env);
    let tok = token::Client::new(&env, &circle.token);
    let rep = ReputationClient::new(&env, &config.reputation);
    let this = env.current_contract_address();

    // 1) Collect the pot: contributions already escrowed by payers, plus
    //    slashes from active members who missed. Track slashed_total before
    //    this cycle so we can compute the keeper's share.
    let old_slashed_total = circle.slashed_total;
    let mut pot: i128 = if all_paid { circle.pot_per_cycle } else { 0 };
    let mut payers: Vec<Address> = vec![&env];
    let mut slashed_who: Vec<Address> = vec![&env];
    let mut slashed_amt: Vec<i128> = vec![&env];
    let mut cycle_slashed: i128 = 0;
    for (idx, m) in (0_u32..).zip(members.iter()) {
        let mut st = cached_states.get(idx).unwrap();
        if st.defaulted {
            continue;
        }
        if crate::storage::is_paid(&env, circle_id, cycle, &m) {
            if !all_paid {
                pot += circle.contribution;
            }
            payers.push_back(m.clone());
        } else {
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
                // A default reduces the expected pot for future cycles.
                circle.pot_per_cycle -= circle.contribution;
                crate::events::defaulted(&env, circle_id, &m);
                rep.report_default(&this, &m, &(circle_id as u64));
                let mut stats = crate::storage::read_member_stats(&env, &m);
                stats.circles_defaulted += 1;
                crate::storage::write_member_stats(&env, &m, &stats);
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
        // Use cached state when m is in the members list.
        let mut m_st: Option<MemberState> = None;
        for (idx, mem) in (0_u32..).zip(members.iter()) {
            if mem == m {
                m_st = Some(cached_states.get(idx).unwrap());
                break;
            }
        }
        let st = m_st.unwrap_or_else(|| crate::storage::read_member(&env, circle_id, &m));
        if !st.received && !st.defaulted {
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
            let net_pot = pot - keeper_reward - fee;
            if fee > 0 {
                tok.transfer(&this, &config.fee_recipient, &fee);
            }
            // Pay referral bonus from recipient's net payout if applicable.
            let mut st = crate::storage::read_member(&env, circle_id, &r);
            let referral_amount = if config.referral_bps > 0 {
                if let Some(ref referrer) = st.referrer.clone() {
                    let amt = net_pot * config.referral_bps as i128 / 10_000;
                    if amt > 0 {
                        tok.transfer(&this, referrer, &amt);
                        crate::events::referral(&env, circle_id, referrer, amt);
                    }
                    amt
                } else {
                    0
                }
            } else {
                0
            };
            let payout_pot = net_pot - referral_amount;
            if payout_pot > 0 {
                tok.transfer(&this, &r, &payout_pot);
            }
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
            // Full-default: stall the circle so an admin can decide what to do.
            circle.status = crate::types::CircleStatus::Stalled;
            circle.full_default_at = Some(now);
            crate::storage::write_circle(&env, circle_id, &circle);
            crate::events::settle(
                &env,
                circle_id,
                cycle,
                &payers,
                cycle_slashed,
                None,
            );
            env.storage().instance().remove(&guard_key);
            return;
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
    //    advance the cycle. Use cached states to avoid re-reading storage.
    let mut done = true;
    for (idx, _m) in (0_u32..).zip(members.iter()) {
        let st = cached_states.get(idx).unwrap();
        if !st.defaulted && !st.received {
            done = false;
            break;
        }
    }
    if done {
        circle.status = CircleStatus::Completed;
        circle.ended_at = now;
        for m in members.iter() {
            let mut st = crate::storage::read_member(&env, circle_id, &m);
            if !st.defaulted {
                if st.deposit_remaining > 0 {
                    tok.transfer(&this, &m, &st.deposit_remaining);
                    st.deposit_remaining = 0;
                    crate::storage::write_member(&env, circle_id, &m, &st);
                }
                rep.report_completion(&this, &m, &(circle_id as u64));
                let mut stats = crate::storage::read_member_stats(&env, &m);
                stats.circles_completed += 1;
                crate::storage::write_member_stats(&env, &m, &stats);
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
