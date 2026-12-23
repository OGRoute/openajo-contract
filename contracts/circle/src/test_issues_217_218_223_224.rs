#![cfg(test)]
//! Tests for #217 (configurable creation fee), #218 (keeper-reward cap),
//! #223 (partial-cancel event) and #224 (force-skip a cycle).

extern crate std;

use crate::errors::Error;
use crate::test_utils::{
    advance_past_deadline, create_full_circle, setup, Fixture, CONTRIB, DEPOSIT, PERIOD,
};
use crate::types::CircleStatus;
use crate::MAX_KEEPER_REWARD_BPS;
use soroban_sdk::testutils::{Address as _, Events, MockAuth, MockAuthInvoke};
use soroban_sdk::{
    symbol_short,
    token::{StellarAssetClient, TokenClient},
    vec, Address, IntoVal, Symbol, Val, Vec,
};

/// `create_circle` with a caller-chosen `keeper_reward_bps` and otherwise
/// fixture defaults; `None` on success, otherwise the contract error.
fn try_create_with_keeper(f: &Fixture, keeper_reward_bps: u32) -> Option<soroban_sdk::Error> {
    match f.client.try_create_circle(
        &f.members[0],
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &PERIOD,
        &None,
        &0,
        &false,
        &false,
        &keeper_reward_bps,
    ) {
        Ok(_) => None,
        Err(Ok(e)) => Some(e),
        Err(Err(e)) => panic!("unexpected invoke error: {e:?}"),
    }
}

// ---- #217: configurable protocol fee per circle creation -------------------

#[test]
fn creation_fee_defaults_to_zero_and_charges_nothing() {
    let f = setup();
    let config = f.client.get_config();
    assert_eq!(config.creation_fee, 0);
    assert_eq!(config.creation_fee_token, None);

    // Default fee_recipient is the admin; a zero fee must not move funds.
    let id = create_full_circle(&f);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Active);
    assert_eq!(f.token.balance(&f.members[0]), 1_000 - DEPOSIT);
    assert_eq!(f.token.balance(&config.fee_recipient), 0);
    assert_eq!(f.client.get_total_fees_collected(), 0);
}

#[test]
fn creation_fee_is_charged_to_fee_recipient_before_escrow() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    let fee_recipient = Address::generate(&f.env);
    f.client.set_fee(&0, &fee_recipient);
    f.client.set_creation_fee(&25, &f.token.address);

    let config = f.client.get_config();
    assert_eq!(config.creation_fee, 25);
    assert_eq!(config.creation_fee_token, Some(f.token.address.clone()));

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
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Open);
    // Creator paid the 25 fee plus the 150 escrowed deposit; only the
    // deposit sits in the contract, the fee went straight to the recipient.
    assert_eq!(f.token.balance(a), 1_000 - 25 - DEPOSIT);
    assert_eq!(f.token.balance(&fee_recipient), 25);
    assert_eq!(f.token.balance(&f.client.address), DEPOSIT);
    // Creation fees feed the same cumulative counter as settlement fees.
    assert_eq!(f.client.get_total_fees_collected(), 25);
}

#[test]
fn creation_fee_can_be_denominated_in_a_different_token() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    let admin = f.client.get_config().admin;
    let fee_recipient = Address::generate(&f.env);
    f.client.set_fee(&0, &fee_recipient);

    // A second SAC token, used only for the creation fee.
    let sac2 = f.env.register_stellar_asset_contract_v2(admin);
    let fee_token = TokenClient::new(&f.env, &sac2.address());
    StellarAssetClient::new(&f.env, &sac2.address()).mint(a, &500);

    f.client.set_creation_fee(&10, &fee_token.address);
    f.client.create_circle(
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
    // Circle-token balance only lost the escrowed deposit; the fee moved
    // in the fee token.
    assert_eq!(f.token.balance(a), 1_000 - DEPOSIT);
    assert_eq!(fee_token.balance(a), 500 - 10);
    assert_eq!(fee_token.balance(&fee_recipient), 10);
    assert_eq!(f.token.balance(&fee_recipient), 0);
}

#[test]
fn explicit_zero_creation_fee_is_a_no_op() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    let fee_recipient = Address::generate(&f.env);
    f.client.set_fee(&0, &fee_recipient);
    f.client.set_creation_fee(&0, &f.token.address);

    f.client.create_circle(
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
    assert_eq!(f.token.balance(a), 1_000 - DEPOSIT);
    assert_eq!(f.token.balance(&fee_recipient), 0);
    assert_eq!(f.client.get_total_fees_collected(), 0);
}

#[test]
fn set_creation_fee_emits_fee_updated_event() {
    let f = setup();
    let fee_recipient = Address::generate(&f.env);
    f.client.set_fee(&0, &fee_recipient);
    f.client.set_creation_fee(&42, &f.token.address);

    // Capture immediately: views afterwards would replace the event buffer.
    let events = f.env.events().all().filter_by_contract(&f.client.address);
    let topics: Vec<Val> = vec![
        &f.env,
        symbol_short!("circle").into_val(&f.env),
        Symbol::new(&f.env, "fee_updated").into_val(&f.env),
    ];
    let expected = vec![
        &f.env,
        (
            f.client.address.clone(),
            topics,
            (42i128, f.token.address.clone(), fee_recipient.clone()).into_val(&f.env),
        ),
    ];
    assert_eq!(events, expected);
}

#[test]
fn negative_creation_fee_panics_bad_params() {
    let f = setup();
    assert_eq!(
        f.client.try_set_creation_fee(&-1, &f.token.address),
        Err(Ok(Error::BadParams.into()))
    );
    assert_eq!(f.client.get_config().creation_fee, 0);
}

#[test]
fn non_admin_cannot_set_creation_fee() {
    let f = setup();
    let stranger = Address::generate(&f.env);
    f.env.mock_auths(&[MockAuth {
        address: &stranger,
        invoke: &MockAuthInvoke {
            contract: &f.client.address,
            fn_name: "set_creation_fee",
            args: (25i128, f.token.address.clone()).into_val(&f.env),
            sub_invokes: &[],
        },
    }]);
    assert!(f
        .client
        .try_set_creation_fee(&25, &f.token.address)
        .is_err());
    assert_eq!(f.client.get_config().creation_fee, 0);
    assert_eq!(f.client.get_config().creation_fee_token, None);
    assert_eq!(f.client.total_circles(), 0);
}

// ---- #218: keeper_reward_bps upper bound -----------------------------------

#[test]
fn keeper_reward_at_max_is_accepted() {
    let f = setup();
    assert_eq!(MAX_KEEPER_REWARD_BPS, 500);
    assert_eq!(try_create_with_keeper(&f, MAX_KEEPER_REWARD_BPS), None);
    assert_eq!(
        f.client.get_circle(&0).keeper_reward_bps,
        MAX_KEEPER_REWARD_BPS
    );
}

#[test]
fn keeper_reward_above_max_panics_bad_params() {
    let f = setup();
    for bps in [MAX_KEEPER_REWARD_BPS + 1, 10_000] {
        assert_eq!(
            try_create_with_keeper(&f, bps),
            Some(Error::BadParams.into()),
            "keeper_reward_bps={bps} must revert"
        );
    }
    // Nothing was created and no deposit escrowed for the rejected calls.
    assert_eq!(f.client.total_circles(), 0);
    assert_eq!(f.token.balance(&f.members[0]), 1_000);
}

// ---- #223: partial-cancel event --------------------------------------------

#[test]
fn cancel_emits_circle_cancelled_partial_with_counts() {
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
    f.client.join(&id, b); // 2 of 3 seats: still Open, so cancellable.

    f.client.cancel(&id, a);
    // Capture immediately: the assertions below read state via views.
    let events = f.env.events().all().filter_by_contract(&f.client.address);

    // Existing behaviour unchanged: deposits refunded, circle Cancelled.
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Cancelled);
    assert_eq!(f.token.balance(a), 1_000);
    assert_eq!(f.token.balance(b), 1_000);
    assert_eq!(f.token.balance(&f.client.address), 0);

    let cancel_topics: Vec<Val> = vec![
        &f.env,
        symbol_short!("circle").into_val(&f.env),
        symbol_short!("cancel").into_val(&f.env),
    ];
    let partial_topics: Vec<Val> = vec![
        &f.env,
        symbol_short!("circle").into_val(&f.env),
        Symbol::new(&f.env, "circle_cancelled_partial").into_val(&f.env),
    ];
    // #26: each refunded deposit emits a `refund` event, before the cancel
    // and partial-cancel summary events.
    let refund_topics: Vec<Val> = vec![
        &f.env,
        symbol_short!("circle").into_val(&f.env),
        symbol_short!("refund").into_val(&f.env),
    ];
    let expected = vec![
        &f.env,
        (
            f.client.address.clone(),
            refund_topics.clone(),
            (id, a.clone(), DEPOSIT).into_val(&f.env),
        ),
        (
            f.client.address.clone(),
            refund_topics,
            (id, b.clone(), DEPOSIT).into_val(&f.env),
        ),
        (f.client.address.clone(), cancel_topics, id.into_val(&f.env)),
        (
            f.client.address.clone(),
            partial_topics,
            // refunded_count = 2 (both members had a deposit > 0),
            // total_members = 2 (creator + one joiner of a 3-seat circle).
            (id, 2u32, 2u32).into_val(&f.env),
        ),
    ];
    assert_eq!(events, expected);
}

#[test]
fn cancel_partial_counts_only_members_actually_refunded() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    // Zero-deposit circle with only the creator: no deposit is refunded.
    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &0,
        &3,
        &PERIOD,
        &None,
        &0,
        &false,
        &false,
        &0u32,
    );
    f.client.cancel(&id, a);
    let events = f.env.events().all().filter_by_contract(&f.client.address);

    let cancel_topics: Vec<Val> = vec![
        &f.env,
        symbol_short!("circle").into_val(&f.env),
        symbol_short!("cancel").into_val(&f.env),
    ];
    let partial_topics: Vec<Val> = vec![
        &f.env,
        symbol_short!("circle").into_val(&f.env),
        Symbol::new(&f.env, "circle_cancelled_partial").into_val(&f.env),
    ];
    let expected = vec![
        &f.env,
        (f.client.address.clone(), cancel_topics, id.into_val(&f.env)),
        (
            f.client.address.clone(),
            partial_topics,
            (id, 0u32, 1u32).into_val(&f.env),
        ),
    ];
    assert_eq!(events, expected);
}

// ---- #224: force-skip a cycle ----------------------------------------------

#[test]
fn admin_force_skip_rolls_pot_into_next_cycle() {
    let f = setup();
    let [a, b, c] = &f.members;
    let id = create_full_circle(&f);

    // Cycle 0: a and b contribute; c has not. Skip before the deadline.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    f.client.force_skip_cycle(&id);
    // Capture immediately — views below replace the event buffer.
    let events = f.env.events().all().filter_by_contract(&f.client.address);
    crate::test_utils::assert_balance_invariant(&f, id);

    let circle = f.client.get_circle(&id);
    assert_eq!(circle.status, CircleStatus::Active);
    assert_eq!(circle.current_cycle, 1);
    // The 200 already escrowed for cycle 0 is carried over, not paid out.
    assert_eq!(circle.carried_pot, 2 * CONTRIB);
    assert_eq!(f.client.pot_preview(&id), 2 * CONTRIB + 3 * CONTRIB);
    // Recipient a forfeited this turn; nobody was paid or slashed.
    assert!(f.client.get_member(&id, a).received);
    assert!(!f.client.get_member(&id, b).received);
    assert_eq!(f.token.balance(a), 1_000 - DEPOSIT - CONTRIB);
    assert_eq!(f.client.get_member(&id, c).misses, 0);
    assert_eq!(
        f.token.balance(&f.client.address),
        3 * DEPOSIT + 2 * CONTRIB
    );

    let skip_topics: Vec<Val> = vec![
        &f.env,
        symbol_short!("circle").into_val(&f.env),
        Symbol::new(&f.env, "cycle_skipped").into_val(&f.env),
    ];
    let expected = vec![
        &f.env,
        (
            f.client.address.clone(),
            skip_topics,
            (id, 0u32, 2 * CONTRIB, Some(a.clone())).into_val(&f.env),
        ),
    ];
    assert_eq!(events, expected);

    // Cycle 1: everyone contributes again (Paid flags were cleared) and
    // settlement pays b — the next recipient — the carried 200 plus this
    // cycle's 300 pot.
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, b);
    crate::test_utils::assert_balance_invariant(&f, id);
    assert_eq!(f.client.get_circle(&id).carried_pot, 0);
    assert_eq!(f.client.get_circle(&id).current_cycle, 2);
    assert!(f.client.get_member(&id, b).received);
    // b: 1000 - 150 deposit - 100 (cycle 0) - 100 (cycle 1) + 500 pot.
    assert_eq!(
        f.token.balance(b),
        1_000 - DEPOSIT - 2 * CONTRIB + 5 * CONTRIB
    );
    // a never received a payout; c has not yet either.
    assert_eq!(f.token.balance(a), 1_000 - DEPOSIT - 2 * CONTRIB);
    assert_eq!(f.token.balance(c), 1_000 - DEPOSIT - CONTRIB);
}

#[test]
fn force_skip_before_any_contribution_carries_zero() {
    let f = setup();
    let id = create_full_circle(&f);
    f.client.force_skip_cycle(&id);
    crate::test_utils::assert_balance_invariant(&f, id);

    let circle = f.client.get_circle(&id);
    assert_eq!(circle.current_cycle, 1);
    assert_eq!(circle.carried_pot, 0);
    assert!(f.client.get_member(&id, &f.members[0]).received);

    // The circle then runs normally from the next recipient.
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, &f.members[0]);
    crate::test_utils::assert_balance_invariant(&f, id);
    assert_eq!(
        f.token.balance(&f.members[1]),
        1_000 - DEPOSIT - CONTRIB + 3 * CONTRIB
    );
}

#[test]
fn non_admin_cannot_force_skip_cycle() {
    let f = setup();
    let id = create_full_circle(&f);
    let stranger = Address::generate(&f.env);
    f.env.mock_auths(&[MockAuth {
        address: &stranger,
        invoke: &MockAuthInvoke {
            contract: &f.client.address,
            fn_name: "force_skip_cycle",
            args: (id,).into_val(&f.env),
            sub_invokes: &[],
        },
    }]);
    assert!(f.client.try_force_skip_cycle(&id).is_err());
    assert_eq!(f.client.get_circle(&id).current_cycle, 0);
    assert_eq!(f.client.get_circle(&id).carried_pot, 0);
}

#[test]
fn force_skip_completed_circle_reverts() {
    let f = setup();
    let id = create_full_circle(&f);
    for _ in 0..3 {
        for m in f.members.iter() {
            f.client.contribute(&id, m);
        }
        f.client.settle_cycle(&id, &f.members[0]);
        crate::test_utils::assert_balance_invariant(&f, id);
    }
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);
    assert_eq!(
        f.client.try_force_skip_cycle(&id),
        Err(Ok(Error::BadStatus.into()))
    );
}

#[test]
fn force_skip_open_or_cancelled_circle_reverts() {
    let f = setup();
    let [a, _b, _c] = &f.members;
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
    // Open (not yet Active): nothing to skip.
    assert_eq!(
        f.client.try_force_skip_cycle(&id),
        Err(Ok(Error::BadStatus.into()))
    );
    f.client.cancel(&id, a);
    // Cancelled: also not skippable.
    assert_eq!(
        f.client.try_force_skip_cycle(&id),
        Err(Ok(Error::BadStatus.into()))
    );
}

#[test]
fn force_skip_at_or_after_deadline_reverts() {
    let f = setup();
    let id = create_full_circle(&f);
    f.client.contribute(&id, &f.members[0]);
    advance_past_deadline(&f, id);
    assert_eq!(
        f.client.try_force_skip_cycle(&id),
        Err(Ok(Error::BadStatus.into()))
    );
    // The contribution is untouched: the normal settle path still applies.
    let circle = f.client.get_circle(&id);
    assert_eq!(circle.current_cycle, 0);
    assert_eq!(circle.carried_pot, 0);
    assert!(f.client.has_paid(&id, &f.members[0]));
}

#[test]
fn force_skip_of_last_recipient_completes_and_refunds_carried_pot() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &2,
        &PERIOD,
        &None,
        &0,
        &false,
        &false,
        &0u32,
    );
    f.client.join(&id, b);
    // Cycle 0 settles normally: a receives the 200 pot.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    f.client.settle_cycle(&id, a);
    crate::test_utils::assert_balance_invariant(&f, id);
    // Cycle 1: b (the last recipient) is the defaulted one; b already paid.
    f.client.contribute(&id, b);
    f.client.force_skip_cycle(&id);
    crate::test_utils::assert_balance_invariant(&f, id);

    // Skipping the final turn completes the circle: b's escrowed cycle-1
    // contribution is refunded and both deposits are returned.
    let circle = f.client.get_circle(&id);
    assert_eq!(circle.status, CircleStatus::Completed);
    assert_eq!(circle.carried_pot, 0);
    // a: 1000 -150 -100 +200 (pot) +150 (deposit back) = 1100.
    assert_eq!(f.token.balance(a), 1_100);
    // b: 1000 -150 -100 -100 (cycle 1) +100 (refunded) +150 (deposit) = 900.
    assert_eq!(f.token.balance(b), 900);
    assert_eq!(f.token.balance(&f.client.address), 0);
}
