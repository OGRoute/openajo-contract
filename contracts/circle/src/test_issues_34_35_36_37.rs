//! Tests for #34 (emergency pause), #35 (join deadline and `expire`), #36
//! (`transfer_creator`) and #37 (sole creator leaving).

extern crate std;

use crate::errors::Error;
use crate::test_utils::{
    advance_past_deadline, create_full_circle, params, setup, Fixture, CONTRIB, DEPOSIT, PERIOD,
};
use crate::types::CircleStatus;
use soroban_sdk::{
    symbol_short,
    testutils::{Events, Ledger},
    vec, IntoVal, Symbol, Val, Vec,
};

/// Whether the last invocation emitted a `("circle", action)` event.
fn emitted(f: &Fixture, action: &str) -> bool {
    let topics: Vec<Val> = vec![
        &f.env,
        symbol_short!("circle").into_val(&f.env),
        Symbol::new(&f.env, action).into_val(&f.env),
    ];
    let events = f.env.events().all().filter_by_contract(&f.client.address);
    let xdr_topics: std::vec::Vec<soroban_sdk::xdr::ScVal> = topics
        .iter()
        .map(|t| soroban_sdk::TryFromVal::try_from_val(&f.env, &t).unwrap())
        .collect();
    events.events().iter().any(|e| {
        let soroban_sdk::xdr::ContractEventBody::V0(body) = &e.body;
        body.topics.as_slice() == xdr_topics.as_slice()
    })
}

/// An `Open` circle of `size` created by member 0, with an optional deadline.
fn open_circle(f: &Fixture, size: u32, join_deadline: Option<u64>) -> u32 {
    let mut p = params(&f.env, &f.token.address, size);
    p.join_deadline = join_deadline;
    f.client.create_circle_with_params(&f.members[0], &p)
}

fn set_time(f: &Fixture, t: u64) {
    f.env.ledger().with_mut(|l| l.timestamp = t);
}

fn balances(f: &Fixture) -> [i128; 3] {
    let [a, b, c] = &f.members;
    [f.token.balance(a), f.token.balance(b), f.token.balance(c)]
}

// ---------------------------------------------------------------- #34 pause

#[test]
fn pause_blocks_every_way_new_funds_enter() {
    let f = setup();
    let [a, b, c] = &f.members;
    let open = open_circle(&f, 3, None);
    let active = {
        let id = open_circle(&f, 2, None);
        f.client.join(&id, b);
        id
    };
    let before = balances(&f);

    f.client.set_paused(&true);
    assert!(emitted(&f, "paused"));
    assert!(f.client.is_paused());

    let p = params(&f.env, &f.token.address, 3);
    assert_eq!(
        f.client.try_create_circle_with_params(a, &p),
        Err(Ok(Error::Paused.into()))
    );
    assert_eq!(
        f.client.try_create_circle(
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
        ),
        Err(Ok(Error::Paused.into()))
    );
    assert_eq!(f.client.try_join(&open, c), Err(Ok(Error::Paused.into())));
    assert_eq!(
        f.client.try_join_circle(&open, c, &None),
        Err(Ok(Error::Paused.into()))
    );
    assert_eq!(
        f.client.try_contribute(&active, a),
        Err(Ok(Error::Paused.into()))
    );
    assert_eq!(
        f.client.try_contribute_for(&active, c, a),
        Err(Ok(Error::Paused.into()))
    );
    assert_eq!(
        f.client.try_prepay_contribution(&active, a, &1),
        Err(Ok(Error::Paused.into()))
    );
    assert_eq!(balances(&f), before, "nothing moved while paused");

    f.client.set_paused(&false);
    assert!(!f.client.is_paused());
    f.client.join(&open, c);
    f.client.contribute(&active, a);
}

#[test]
fn leave_and_cancel_work_while_paused() {
    let f = setup();
    let [_, b, c] = &f.members;
    let id = open_circle(&f, 3, None);
    f.client.join(&id, b);
    f.client.set_paused(&true);

    f.client.leave(&id, b);
    assert_eq!(balances(&f), [1_000 - DEPOSIT, 1_000, 1_000]);
    f.client.cancel(&id, &f.members[0]);
    assert_eq!(balances(&f), [1_000, 1_000, 1_000]);
    assert_eq!(f.token.balance(&f.client.address), 0);
    assert_eq!(f.token.balance(c), 1_000);
}

#[test]
fn settlement_works_while_paused_and_slashes_who_could_not_pay() {
    let f = setup();
    let id = create_full_circle(&f);
    f.client.set_paused(&true);
    advance_past_deadline(&f, id);

    f.client.settle_cycle(&id, &f.members[0]);

    // Documented consequence: the deadline passed during the pause, so every
    // member is slashed one contribution and member 0 receives the pot.
    let [a, b, _] = &f.members;
    assert_eq!(
        f.client.get_member(&id, b).deposit_remaining,
        DEPOSIT - CONTRIB
    );
    assert_eq!(f.token.balance(a), 1_000 - DEPOSIT + 3 * CONTRIB);
}

#[test]
#[should_panic]
fn only_the_admin_can_pause() {
    let f = setup();
    f.env.set_auths(&[]);
    f.client.set_paused(&true);
}

// ------------------------------------------------------- #35 join deadline

#[test]
fn expire_refunds_every_member_exactly() {
    let f = setup();
    let [_, b, c] = &f.members;
    set_time(&f, 1_000);
    let id = open_circle(&f, 4, Some(2_000));
    f.client.join(&id, b);
    f.client.join(&id, c);
    assert_eq!(f.token.balance(&f.client.address), 3 * DEPOSIT);

    set_time(&f, 2_001);
    // No signature from anyone: expiry is permissionless.
    f.env.set_auths(&[]);
    f.client.expire(&id);
    assert!(emitted(&f, "expire"));

    assert_eq!(balances(&f), [1_000, 1_000, 1_000]);
    assert_eq!(f.token.balance(&f.client.address), 0);
    let circle = f.client.get_circle(&id);
    assert_eq!(circle.status, CircleStatus::Cancelled);
    assert_eq!(circle.ended_at, 2_001);
}

#[test]
fn the_deadline_second_still_accepts_joins_and_refuses_expiry() {
    let f = setup();
    let [_, b, c] = &f.members;
    set_time(&f, 1_000);
    let id = open_circle(&f, 3, Some(2_000));

    set_time(&f, 2_000);
    f.client.join(&id, b);
    assert_eq!(f.client.try_expire(&id), Err(Ok(Error::NotDue.into())));

    set_time(&f, 2_001);
    assert_eq!(f.client.try_join(&id, c), Err(Ok(Error::JoinClosed.into())));
}

#[test]
#[should_panic(expected = "Error(Contract, #10)")]
fn expire_before_the_deadline_panics() {
    let f = setup();
    set_time(&f, 1_000);
    let id = open_circle(&f, 3, Some(2_000));
    f.client.expire(&id);
}

#[test]
fn expire_needs_a_deadline_and_an_open_circle() {
    let f = setup();
    let none = open_circle(&f, 3, None);
    assert_eq!(f.client.try_expire(&none), Err(Ok(Error::BadStatus.into())));

    // A circle that filled in time can never be expired.
    set_time(&f, 1_000);
    let filled = open_circle(&f, 2, Some(2_000));
    f.client.join(&filled, &f.members[1]);
    set_time(&f, 5_000);
    assert_eq!(
        f.client.try_expire(&filled),
        Err(Ok(Error::BadStatus.into()))
    );
}

#[test]
fn a_deadline_that_is_not_in_the_future_is_rejected() {
    let f = setup();
    set_time(&f, 1_000);
    let mut p = params(&f.env, &f.token.address, 3);
    p.join_deadline = Some(1_000);
    assert_eq!(
        f.client.try_create_circle_with_params(&f.members[0], &p),
        Err(Ok(Error::BadParams.into()))
    );
}

#[test]
fn expire_works_while_paused() {
    let f = setup();
    set_time(&f, 1_000);
    let id = open_circle(&f, 3, Some(2_000));
    f.client.set_paused(&true);
    set_time(&f, 2_001);
    f.client.expire(&id);
    assert_eq!(f.token.balance(&f.members[0]), 1_000);
}

// --------------------------------------------------- #36 transfer_creator

#[test]
fn after_transferring_the_creator_role_the_old_creator_can_leave() {
    let f = setup();
    let [a, b, _] = &f.members;
    let id = open_circle(&f, 3, None);
    f.client.join(&id, b);

    f.client.transfer_creator(&id, a, b);
    assert!(emitted(&f, "creator"));
    assert_eq!(f.client.get_circle(&id).creator, *b);

    f.client.leave(&id, a);
    assert_eq!(f.token.balance(a), 1_000);
    assert_eq!(f.client.get_members(&id), vec![&f.env, b.clone()]);

    // The new creator holds the creator powers; the old one does not.
    assert_eq!(
        f.client.try_cancel(&id, a),
        Err(Ok(Error::NotCreator.into()))
    );
    f.client.cancel(&id, b);
    assert_eq!(f.token.balance(b), 1_000);
}

#[test]
#[should_panic(expected = "Error(Contract, #6)")]
fn transferring_to_a_non_member_panics() {
    let f = setup();
    let [a, _, c] = &f.members;
    let id = open_circle(&f, 3, None);
    f.client.transfer_creator(&id, a, c);
}

#[test]
fn transfer_creator_checks_the_caller_the_target_and_the_status() {
    let f = setup();
    let [a, b, c] = &f.members;
    let id = open_circle(&f, 3, None);
    f.client.join(&id, b);

    assert_eq!(
        f.client.try_transfer_creator(&id, b, a),
        Err(Ok(Error::NotCreator.into()))
    );
    assert_eq!(
        f.client.try_transfer_creator(&id, a, a),
        Err(Ok(Error::BadParams.into()))
    );
    f.client.join(&id, c);
    assert_eq!(
        f.client.try_transfer_creator(&id, a, b),
        Err(Ok(Error::BadStatus.into()))
    );
}

#[test]
fn the_open_circle_cap_follows_the_creator_role() {
    let f = setup();
    let [a, b, _] = &f.members;
    f.client.set_open_circle_cap(&1);
    let first = open_circle(&f, 3, None);
    f.client.join(&first, b);
    let p = params(&f.env, &f.token.address, 3);

    f.client.transfer_creator(&first, a, b);

    // a's slot is free again; b's is now taken.
    f.client.create_circle_with_params(a, &p);
    assert_eq!(
        f.client.try_create_circle_with_params(b, &p),
        Err(Ok(Error::OpenCircleCapExceeded.into()))
    );
}

#[test]
fn transfer_to_a_member_already_at_the_cap_is_refused() {
    let f = setup();
    let [a, b, _] = &f.members;
    f.client.set_open_circle_cap(&1);
    let p = params(&f.env, &f.token.address, 3);
    let first = f.client.create_circle_with_params(a, &p);
    f.client.create_circle_with_params(b, &p);
    f.client.join(&first, b);

    assert_eq!(
        f.client.try_transfer_creator(&first, a, b),
        Err(Ok(Error::OpenCircleCapExceeded.into()))
    );
    assert_eq!(f.client.get_circle(&first).creator, *a);
}

// ---------------------------------------------------- #37 sole creator leave

#[test]
fn a_sole_creator_leaving_cancels_and_is_refunded() {
    let f = setup();
    let a = &f.members[0];
    f.client.set_open_circle_cap(&1);
    let id = open_circle(&f, 3, None);
    assert_eq!(f.token.balance(a), 1_000 - DEPOSIT);

    f.client.leave(&id, a);
    assert!(emitted(&f, "cancel"));

    assert_eq!(f.token.balance(a), 1_000);
    assert_eq!(f.token.balance(&f.client.address), 0);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Cancelled);
    // The open-circle slot is released, as with `cancel`.
    open_circle(&f, 3, None);
}

#[test]
#[should_panic(expected = "Error(Contract, #11)")]
fn a_creator_with_other_members_still_cannot_leave() {
    let f = setup();
    let [a, b, _] = &f.members;
    let id = open_circle(&f, 3, None);
    f.client.join(&id, b);
    f.client.leave(&id, a);
}
