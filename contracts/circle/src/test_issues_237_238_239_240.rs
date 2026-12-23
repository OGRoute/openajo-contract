#![cfg(test)]
//! Tests for #237 (fuzz-found stranded carried pot), #238 (balance
//! invariant view), #239 (third-party keeper settler) and #240 (meta field).

extern crate std;

use crate::errors::Error;
use crate::test_utils::{
    advance_past_deadline, assert_balance_invariant, create_full_circle, setup, Fixture, CONTRIB,
    DEPOSIT, PERIOD,
};
use crate::types::CircleStatus;
use soroban_sdk::{
    testutils::{Address as _, Events, Ledger},
    token::StellarAssetClient,
    Address, BytesN,
};

// ---- #239: third-party keeper settler --------------------------------------
//
// The keeper reward is a cut of *this cycle's slashes* (`keeper_reward_bps`
// of the slashed amount, capped at 500 bps by #218), taken from the pot
// before the recipient is paid — not a cut of the whole pot. The protocol
// fee is then charged on what remains: `(pot - keeper) * fee_bps / 10_000`.

#[test]
fn third_party_keeper_receives_reward_from_slashes_before_recipient() {
    let f = setup();
    let [a, b, c] = &f.members;
    let keeper = Address::generate(&f.env);
    let fee_recipient = Address::generate(&f.env);
    f.client.set_fee(&200, &fee_recipient); // 2 %

    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &PERIOD,
        &None,
        &0,
        &false,
        &false,
        &500u32, // 5 % of slashes — the #218 maximum
    );
    f.client.join(&id, b);
    f.client.join(&id, c);

    // c misses cycle 0: slash 100, pot = 300 (200 paid + 100 slashed).
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    let a_before = f.token.balance(a);
    f.client.settle_cycle(&id, &keeper);
    let events = f.env.events().all().filter_by_contract(&f.client.address);
    assert_balance_invariant(&f, id);

    let slash = CONTRIB; // 100
    let pot = 3 * CONTRIB; // 300
    let keeper_reward = slash * 500 / 10_000; // 5
    let fee = (pot - keeper_reward) * 200 / 10_000; // 5
                                                    // Keeper is a third party — neither creator nor any member.
    assert_ne!(&keeper, a);
    assert_eq!(f.token.balance(&keeper), keeper_reward);
    // Recipient receives pot minus keeper reward minus protocol fee.
    assert_eq!(f.token.balance(a), a_before + pot - keeper_reward - fee);
    assert_eq!(f.token.balance(&fee_recipient), fee);
    assert_eq!(f.client.get_total_fees_collected(), fee);
    // Remaining escrow is exactly the members' remaining deposits.
    assert_eq!(
        f.token.balance(&f.client.address),
        2 * DEPOSIT + (DEPOSIT - slash)
    );
    // The keeper-reward event precedes the payout event.
    let debug = std::format!("{:?}", events);
    let keeper_pos = debug.find("keeperrew").expect("keeper event");
    let payout_pos = debug.find("payout").expect("payout event");
    assert!(
        keeper_pos < payout_pos,
        "keeper must be paid before recipient"
    );
}

#[test]
fn third_party_keeper_with_zero_reward_receives_nothing() {
    let f = setup();
    let [a, b, c] = &f.members;
    let keeper = Address::generate(&f.env);
    let fee_recipient = Address::generate(&f.env);
    f.client.set_fee(&200, &fee_recipient);

    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &PERIOD,
        &None,
        &0,
        &false,
        &false,
        &0u32, // zero keeper reward
    );
    f.client.join(&id, b);
    f.client.join(&id, c);

    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    let a_before = f.token.balance(a);
    f.client.settle_cycle(&id, &keeper);
    assert_balance_invariant(&f, id);

    let pot = 3 * CONTRIB;
    let fee = pot * 200 / 10_000; // no keeper deduction
    assert_eq!(f.token.balance(&keeper), 0);
    assert_eq!(f.token.balance(a), a_before + pot - fee);
    assert_eq!(f.token.balance(&fee_recipient), fee);
}

#[test]
fn keeper_reward_is_zero_when_cycle_has_no_slashes() {
    // A non-zero `keeper_reward_bps` pays nothing out of a fully-paid pot:
    // the reward base is the slashed amount (zero here), never contributions.
    let f = setup();
    let [a, b, c] = &f.members;
    let keeper = Address::generate(&f.env);
    let fee_recipient = Address::generate(&f.env);
    f.client.set_fee(&200, &fee_recipient);

    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &PERIOD,
        &None,
        &0,
        &false,
        &false,
        &500u32,
    );
    f.client.join(&id, b);
    f.client.join(&id, c);
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    let a_before = f.token.balance(a);
    f.client.settle_cycle(&id, &keeper);
    assert_balance_invariant(&f, id);

    assert_eq!(f.token.balance(&keeper), 0);
    let pot = 3 * CONTRIB;
    let fee = pot * 200 / 10_000;
    assert_eq!(f.token.balance(a), a_before + pot - fee);
    assert_eq!(f.token.balance(&fee_recipient), fee);
}

// ---- #240: meta field -------------------------------------------------------

fn bump_ledger(f: &Fixture) {
    f.env.ledger().with_mut(|l| {
        l.sequence_number += 1_000;
        l.timestamp += 100_000;
    });
}

#[test]
fn meta_some_round_trips_and_survives_ledger_bump() {
    let f = setup();
    let [a, b, c] = &f.members;
    let meta = BytesN::<32>::from_array(&f.env, &[7u8; 32]);
    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &PERIOD,
        &Some(meta.clone()),
        &0,
        &false,
        &false,
        &0u32,
    );
    assert_eq!(f.client.get_circle(&id).meta, Some(meta.clone()));

    bump_ledger(&f);
    assert_eq!(f.client.get_circle(&id).meta, Some(meta.clone()));

    // Still there after activation and another bump.
    f.client.join(&id, b);
    f.client.join(&id, c);
    bump_ledger(&f);
    let circle = f.client.get_circle(&id);
    assert_eq!(circle.status, CircleStatus::Active);
    assert_eq!(circle.meta, Some(meta));
}

#[test]
fn meta_none_round_trips_and_survives_ledger_bump() {
    let f = setup();
    let id = create_full_circle(&f);
    assert_eq!(f.client.get_circle(&id).meta, None);

    bump_ledger(&f);
    assert_eq!(f.client.get_circle(&id).meta, None);

    // And after a settlement step plus another bump.
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, &f.members[0]);
    assert_balance_invariant(&f, id);
    bump_ledger(&f);
    assert_eq!(f.client.get_circle(&id).meta, None);
}

// ---- #238: assert_balance_invariant -----------------------------------------

#[test]
fn balance_invariant_holds_at_every_step_of_a_lifecycle() {
    let f = setup();
    let id = create_full_circle(&f);
    assert_balance_invariant(&f, id);
    for _cycle in 0..3u32 {
        for m in f.members.iter() {
            f.client.contribute(&id, m);
            assert_balance_invariant(&f, id); // holds mid-cycle too
        }
        f.client.settle_cycle(&id, &f.members[0]);
        assert_balance_invariant(&f, id);
    }
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);
    assert_balance_invariant(&f, id);
}

#[test]
fn balance_invariant_holds_for_cancelled_circle() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &PERIOD,
        &None,
        &0,
        &false,
        &false,
        &0u32,
    );
    f.client.join(&id, b);
    assert_balance_invariant(&f, id);
    f.client.cancel(&id, a);
    assert_balance_invariant(&f, id);
}

#[test]
fn balance_invariant_unknown_circle_is_not_found() {
    let f = setup();
    assert_eq!(
        f.client.try_assert_balance_invariant(&999),
        Err(Ok(Error::NotFound))
    );
}

#[test]
#[should_panic(expected = "assert_balance_invariant failed")]
fn balance_invariant_panics_with_message_when_escrow_drifts() {
    let f = setup();
    let id = create_full_circle(&f);
    assert_balance_invariant(&f, id);
    // Tamper: tokens appear in the contract with no accounting entry.
    StellarAssetClient::new(&f.env, &f.token.address).mint(&f.client.address, &1);
    f.client.assert_balance_invariant(&id);
}

// ---- #237 regression: fuzz-found stranded carried pot -----------------------
//
// A zero-deposit circle, a force-skipped cycle carrying a pot, then a cycle
// nobody pays: settlement defaults everyone with zero slashes, there is no
// recipient and no payer, and the carried pot used to strand in the contract
// on a Completed circle. The extended fuzz harness (`ForceSkip` op +
// terminal-escrow assertion) finds this; no unit test covered it.

#[test]
fn carried_pot_is_not_stranded_when_everyone_defaults_with_zero_slash() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let keeper = Address::generate(&f.env);
    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &0,
        &2,
        &PERIOD,
        &None,
        &0,
        &false,
        &false,
        &500u32,
    );
    f.client.join(&id, b);

    // Cycle 0: a pays, admin skips before the deadline; a's turn is
    // forfeited and its contribution becomes `carried_pot`.
    f.client.contribute(&id, a);
    f.client.force_skip_cycle(&id);
    assert_balance_invariant(&f, id);
    assert_eq!(f.client.get_circle(&id).carried_pot, CONTRIB);

    // Cycle 1: nobody pays. Zero deposits slash zero, so both members
    // default, there is no recipient/payer/slashed member, and the circle
    // completes — the carried pot must be split among the members
    // (the same fallback `force_skip_cycle` uses), not stranded.
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, &keeper);
    assert_balance_invariant(&f, id);

    let circle = f.client.get_circle(&id);
    assert_eq!(circle.status, CircleStatus::Completed);
    assert_eq!(circle.carried_pot, 0);
    assert_eq!(f.token.balance(&f.client.address), 0);
    assert_eq!(f.token.balance(a), 1_000 - CONTRIB + CONTRIB / 2);
    assert_eq!(f.token.balance(b), 1_000 + CONTRIB / 2);
    assert_eq!(f.token.balance(&keeper), 0);
}
