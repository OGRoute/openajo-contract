#![no_main]
//! Drives arbitrary sequences of `circle` entry-point calls and checks:
//!
//! 1. every failure is an expected contract `Error` (never a host panic, an
//!    arithmetic overflow or an unexpected trap),
//! 2. value is conserved: member balances plus contract escrow always equal
//!    what was minted, escrow always equals deposits remaining + escrowed
//!    contributions for the current cycle + any carried (force-skipped) pot,
//!    and a terminal circle leaves the contract empty,
//! 3. the pot a settlement will pay out (`pot_preview`) equals contributions
//!    escrowed for the cycle *plus* slashes taken from non-payers' deposits
//!    (a slash replaces the missed contribution) plus the carried pot,
//! 4. no member receives (or forfeits) more than one payout turn per
//!    continuous membership — the `received` flag never clears and never
//!    re-triggers while the member stays in the circle, and
//! 5. every escrowed deposit is accounted for at all times: still remaining,
//!    slashed, or refunded (leave/remove while Open, cancel, and — at
//!    completion — the deposit refunds returned by the final settlement).
//!
//! The generated parameters deliberately span partial defaults
//! (`0 < deposit_remaining < contribution` on a miss), zero deposits,
//! third-party keepers, protocol fees, `auto_settle`, randomised payout
//! order, future `start_at`, `meta`, and leave/re-join sequences. A
//! `ForceSkip` op is included because it reaches the one settlement edge the
//! unit tests missed: a carried pot with no payer, no slash and no remaining
//! recipient used to strand in a `Completed` circle (#237).

use arbitrary::Arbitrary;
use circle::{CircleContract, CircleContractClient};
use libfuzzer_sys::fuzz_target;
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    token::{StellarAssetClient, TokenClient},
    Address, BytesN, Env,
};

const ACTORS: usize = 4;
const MINT: i128 = 1_000_000;
/// Bound the work per input so a `#237` CI run stays within its time budget
/// even for large corpus entries (`Vec<Op>` is attacker-chosen length).
const MAX_OPS: usize = 256;

#[derive(Arbitrary, Debug)]
struct Params {
    contribution: u16,
    deposit: u16,
    size: u8,
    period_secs: u16,
    keeper_reward_bps: u16,
    fee_bps: u16,
    meta_seed: u8,
    /// bit 0: auto_settle, bit 1: randomize_order, bit 2: meta present,
    /// bit 3: start_at in the future.
    flags: u8,
}

#[derive(Arbitrary, Debug)]
enum Op {
    Join(u8),
    Leave(u8),
    /// Leave (if a member) and immediately re-join the same actor, exercising
    /// fresh `MemberState` epochs while the circle is still Open.
    Rejoin(u8),
    /// `RemoveMember(creator_idx, target_idx)` by the (would-be) creator.
    RemoveMember(u8, u8),
    Cancel(u8),
    Contribute(u8),
    /// Settle with `keeper = actors[idx % 5]`; index 4 is a dedicated
    /// external keeper who is never a member.
    SettleBy(u8),
    /// Admin force-skip of the current cycle (#224).
    ForceSkip,
    /// Move the ledger past the current cycle deadline.
    PastDeadline,
    /// Advance the ledger timestamp by a small amount.
    Tick(u8),
}

#[derive(Arbitrary, Debug)]
struct Input {
    params: Params,
    ops: Vec<Op>,
}

/// Externally tracked deposit accounting (#237 checks 2 and 5).
#[derive(Default)]
struct Tracker {
    /// Total deposits ever escrowed (creator + every successful join epoch).
    deposits_escrowed: i128,
    /// Deposits refunded by successful leave/remove while Open.
    refunds_open_phase: i128,
    /// Deposits refunded by a successful cancel.
    cancel_refunds: i128,
    prev_slashed_total: i128,
    received_counts: [u32; ACTORS],
    was_received: [bool; ACTORS],
    was_member: [bool; ACTORS],
}

/// Accepts success or a declared contract `Error`; anything else is a bug.
macro_rules! expect_ok_or_contract_error {
    ($call:expr) => {
        match $call {
            Ok(Ok(_)) | Err(Ok(_)) => {}
            other => panic!("unexpected failure (not a contract error): {:?}", other),
        }
    };
}

/// The pot `settle_cycle` would collect right now, modelled from observable
/// state: carried pot + paid contributions + per-non-payer slash capped at
/// their remaining deposit.
fn expected_pot(client: &CircleContractClient, id: u32) -> i128 {
    let circle = client.get_circle(&id);
    let mut pot: i128 = circle.carried_pot;
    for m in client.get_members(&id).iter() {
        let st = client.get_member(&id, &m);
        if !(!st.defaulted && !st.exited) {
            continue;
        }
        if client.has_paid(&id, &m) {
            pot += circle.contribution;
        } else {
            pot += core::cmp::min(st.deposit_remaining, circle.contribution);
        }
    }
    pot
}

#[allow(clippy::too_many_arguments)]
fn check_invariants(
    client: &CircleContractClient,
    token: &TokenClient,
    actors: &[Address],
    extra: &[Address],
    minted: i128,
    id: u32,
    expected_meta: &Option<BytesN<32>>,
    tracker: &mut Tracker,
    ctx: &str,
) {
    let circle = client.get_circle(&id);
    assert_eq!(&circle.meta, expected_meta, "meta drifted ({ctx})");

    // Slashes only ever accumulate, and are bounded by deposits taken.
    assert!(
        circle.slashed_total >= tracker.prev_slashed_total,
        "slashed_total went backwards ({ctx}): {} < {}",
        circle.slashed_total,
        tracker.prev_slashed_total
    );
    tracker.prev_slashed_total = circle.slashed_total;

    let status = format!("{:?}", circle.status);
    let mut deposits_remaining: i128 = 0;
    let mut escrowed_contributions: i128 = 0;
    for m in client.get_members(&id).iter() {
        let st = client.get_member(&id, &m);
        assert!(
            st.deposit_remaining >= 0 && st.deposit_remaining <= circle.deposit,
            "deposit_remaining out of range ({ctx}): {} not in [0, {}]",
            st.deposit_remaining,
            circle.deposit
        );
        if st.defaulted || st.exited {
            assert_eq!(
                st.deposit_remaining, 0,
                "defaulted/exited member still has deposit at risk ({ctx})"
            );
        }
        deposits_remaining += st.deposit_remaining;
        if status == "Active" && client.has_paid(&id, &m) {
            escrowed_contributions += circle.contribution;
        }
    }

    // (2) Escrow accounting: every token in the contract is a remaining
    // deposit, an escrowed contribution for the unsettled cycle, or a
    // carried force-skipped pot.
    let escrow = token.balance(&client.address);
    assert_eq!(
        escrow,
        deposits_remaining + escrowed_contributions + circle.carried_pot,
        "escrow drift ({ctx}): contract {escrow}, accounted {} \
         (deposits {deposits_remaining} + contributions {escrowed_contributions} \
         + carried {})",
        deposits_remaining + escrowed_contributions + circle.carried_pot,
        circle.carried_pot
    );

    // (2 cont.) Token supply is conserved across every holder.
    let held: i128 = actors
        .iter()
        .chain(extra.iter())
        .map(|a| token.balance(a))
        .sum();
    assert_eq!(held + escrow, minted, "supply drifted ({ctx})");

    // (5) Deposit accounting. `create_circle` sets `max_misses = 0`, so no
    // member exits mid-lifecycle here: while Open/Active every escrowed
    // deposit is either still remaining, slashed, or refunded in the open
    // phase. Terminal states additionally require nothing left at risk —
    // every deposit was refunded or slashed.
    match status.as_str() {
        "Open" => assert_eq!(
            deposits_remaining + tracker.refunds_open_phase,
            tracker.deposits_escrowed,
            "open-phase deposit accounting drift ({ctx})"
        ),
        "Active" => assert_eq!(
            deposits_remaining + circle.slashed_total + tracker.refunds_open_phase,
            tracker.deposits_escrowed,
            "active deposit accounting drift ({ctx}): remaining {deposits_remaining} \
             + slashed {} + refunds {} != escrowed {}",
            circle.slashed_total,
            tracker.refunds_open_phase,
            tracker.deposits_escrowed
        ),
        "Cancelled" => {
            assert_eq!(
                deposits_remaining, 0,
                "cancelled circle still has deposits at risk ({ctx})"
            );
            assert_eq!(
                tracker.refunds_open_phase + tracker.cancel_refunds + circle.slashed_total,
                tracker.deposits_escrowed,
                "cancelled deposit accounting drift ({ctx})"
            );
        }
        "Completed" => {
            assert_eq!(
                deposits_remaining, 0,
                "completed circle still has deposits at risk ({ctx})"
            );
            assert_eq!(
                circle.carried_pot, 0,
                "completed circle still carries a pot ({ctx})"
            );
            assert_eq!(escrow, 0, "terminal circle strands escrow ({ctx})");
            // The remainder is exactly the deposit refunds paid out by the
            // final settlement, so it must be non-negative.
            assert!(
                tracker.deposits_escrowed - tracker.refunds_open_phase - circle.slashed_total >= 0,
                "slashed more than was ever escrowed ({ctx})"
            );
        }
        other => panic!("unknown circle status {other} ({ctx})"),
    }

    // (4) No member receives more than one payout turn per continuous
    // membership; leaving (Open phase only) starts a fresh epoch.
    for (i, a) in actors.iter().enumerate() {
        if client.is_member(&id, a) {
            let st = client.get_member(&id, a);
            if tracker.was_member[i] {
                if st.received && !tracker.was_received[i] {
                    tracker.received_counts[i] += 1;
                    assert!(
                        tracker.received_counts[i] <= 1,
                        "member {i} received more than one payout ({ctx})"
                    );
                } else if !st.received && tracker.was_received[i] {
                    panic!("member {i} lost its received flag without leaving ({ctx})");
                }
            } else {
                tracker.received_counts[i] = u32::from(st.received);
            }
            tracker.was_received[i] = st.received;
            tracker.was_member[i] = true;
        } else {
            tracker.was_member[i] = false;
            tracker.was_received[i] = false;
            tracker.received_counts[i] = 0;
        }
    }
}

fuzz_target!(|input: Input| {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);

    let rep_id = env.register(reputation::ReputationContract, ());
    let rep = reputation::ReputationContractClient::new(&env, &rep_id);
    rep.initialize(&admin);
    let circle_id = env.register(CircleContract, ());
    let client = CircleContractClient::new(&env, &circle_id);
    client.initialize(&admin, &rep_id);
    rep.set_reporter(&admin, &circle_id, &true);

    let sac = env.register_stellar_asset_contract_v2(admin.clone());
    let token = TokenClient::new(&env, &sac.address());
    let mint = StellarAssetClient::new(&env, &sac.address());
    let actors: Vec<Address> = (0..ACTORS).map(|_| Address::generate(&env)).collect();
    for a in actors.iter() {
        mint.mint(a, &MINT);
    }
    // Unfunded third parties that can still receive value: the external
    // keeper and the protocol-fee recipient.
    let keeper = Address::generate(&env);
    let fee_recipient = Address::generate(&env);
    let extra: Vec<Address> = std::vec![keeper.clone(), fee_recipient.clone()];
    let minted = MINT * ACTORS as i128;

    // Map raw params into the valid/feasible envelope (with deliberate edge
    // values: deposit below contribution, zero deposit, max keeper/fee)
    // instead of wasting most inputs on parameters `create_circle` rejects.
    let p = &input.params;
    let contribution: i128 = 1 + (p.contribution as i128 % 500);
    let deposit: i128 = p.deposit as i128 % 600;
    let size: u32 = 2 + (p.size as u32 % (ACTORS as u32 - 1)); // 2..=4 actors
    let period_secs: u64 = 3600 + (p.period_secs as u64 % 7200);
    let keeper_reward_bps: u32 = p.keeper_reward_bps as u32 % 501; // 0..=500 cap
    let fee_bps: u32 = p.fee_bps as u32 % 1001; // 0..=1000 cap
    let auto_settle = p.flags & 1 != 0;
    let randomize_order = p.flags & 2 != 0;
    let expected_meta: Option<BytesN<32>> = if p.flags & 4 != 0 {
        Some(BytesN::<32>::from_array(&env, &[p.meta_seed; 32]))
    } else {
        None
    };
    let start_at: u64 = if p.flags & 8 != 0 { 7200 } else { 0 };

    client.set_fee(&fee_bps, &fee_recipient);

    let created = client.try_create_circle(
        &actors[0],
        &token.address,
        &contribution,
        &deposit,
        &size,
        &period_secs,
        &expected_meta,
        &start_at,
        &auto_settle,
        &randomize_order,
        &keeper_reward_bps,
    );
    let id = match created {
        Ok(Ok(id)) => id,
        Err(Ok(_)) => return, // rejected parameters are an expected error
        other => panic!("unexpected create_circle failure: {:?}", other),
    };

    let who = |i: u8| &actors[i as usize % ACTORS];
    let deposit_of = |a: &Address, client: &CircleContractClient| -> i128 {
        if client.is_member(&id, a) {
            client.get_member(&id, a).deposit_remaining
        } else {
            0
        }
    };

    let mut tracker = Tracker {
        deposits_escrowed: deposit,
        ..Tracker::default()
    };
    check_invariants(
        &client,
        &token,
        &actors,
        &extra,
        minted,
        id,
        &expected_meta,
        &mut tracker,
        "after create_circle",
    );

    for op in input.ops.iter().take(MAX_OPS) {
        match op {
            Op::Join(i) => match client.try_join(&id, who(*i)) {
                Ok(Ok(())) => tracker.deposits_escrowed += deposit,
                Err(Ok(_)) => {}
                other => panic!("unexpected join failure: {:?}", other),
            },
            Op::Leave(i) => {
                let before = deposit_of(who(*i), &client);
                match client.try_leave(&id, who(*i)) {
                    Ok(Ok(())) => tracker.refunds_open_phase += before,
                    Err(Ok(_)) => {}
                    other => panic!("unexpected leave failure: {:?}", other),
                }
            }
            Op::Rejoin(i) => {
                let before = deposit_of(who(*i), &client);
                match client.try_leave(&id, who(*i)) {
                    Ok(Ok(())) => tracker.refunds_open_phase += before,
                    Err(Ok(_)) => {}
                    other => panic!("unexpected rejoin-leave failure: {:?}", other),
                }
                check_invariants(
                    &client,
                    &token,
                    &actors,
                    &extra,
                    minted,
                    id,
                    &expected_meta,
                    &mut tracker,
                    &format!("after Rejoin.leave {:?}", op),
                );
                match client.try_join(&id, who(*i)) {
                    Ok(Ok(())) => tracker.deposits_escrowed += deposit,
                    Err(Ok(_)) => {}
                    other => panic!("unexpected rejoin-join failure: {:?}", other),
                }
            }
            Op::RemoveMember(c, m) => {
                let before = deposit_of(who(*m), &client);
                match client.try_remove_member(&id, who(*c), who(*m)) {
                    Ok(Ok(())) => tracker.refunds_open_phase += before,
                    Err(Ok(_)) => {}
                    other => panic!("unexpected remove_member failure: {:?}", other),
                }
            }
            Op::Cancel(i) => {
                let mut before: i128 = 0;
                for mem in client.get_members(&id).iter() {
                    before += client.get_member(&id, &mem).deposit_remaining;
                }
                match client.try_cancel(&id, who(*i)) {
                    Ok(Ok(())) => tracker.cancel_refunds += before,
                    Err(Ok(_)) => {}
                    other => panic!("unexpected cancel failure: {:?}", other),
                }
            }
            Op::Contribute(i) => {
                expect_ok_or_contract_error!(client.try_contribute(&id, who(*i)))
            }
            Op::SettleBy(i) => {
                // (3) Cross-check the pot the contract says it will pay
                // against the independently modelled pot, when Active.
                if format!("{:?}", client.get_circle(&id).status) == "Active" {
                    assert_eq!(
                        client.pot_preview(&id),
                        expected_pot(&client, id),
                        "pot_preview drifted from modelled pot before {:?}",
                        op
                    );
                }
                let keeper_addr = if *i as usize % (ACTORS + 1) == ACTORS {
                    &keeper
                } else {
                    who(*i)
                };
                expect_ok_or_contract_error!(client.try_settle_cycle(&id, keeper_addr))
            }
            Op::ForceSkip => {
                expect_ok_or_contract_error!(client.try_force_skip_cycle(&id))
            }
            Op::PastDeadline => {
                let deadline = client.cycle_deadline(&id);
                env.ledger().with_mut(|l| l.timestamp = deadline + 1);
            }
            Op::Tick(s) => {
                env.ledger().with_mut(|l| l.timestamp += *s as u64);
            }
        }

        check_invariants(
            &client,
            &token,
            &actors,
            &extra,
            minted,
            id,
            &expected_meta,
            &mut tracker,
            &format!("after {:?}", op),
        );
    }
});
