#![cfg(test)]
//! #342: `receive_transfer`, the entry point that matches an incoming token
//! transfer to a circle and a member, and rejects anything unexpected.

use crate::errors::Error;
use crate::test_utils::{advance_past_deadline, create_full_circle, funded_member, setup, CONTRIB};
use soroban_sdk::testutils::{Address as _, Events as _};
use soroban_sdk::{symbol_short, Address, IntoVal, Symbol};

fn failed_with<T, C, I>(
    result: Result<Result<T, C>, Result<soroban_sdk::Error, I>>,
) -> Option<Error> {
    match result {
        Err(Ok(e)) => Error::try_from(e).ok(),
        _ => None,
    }
}

#[test]
fn a_transfer_is_matched_to_its_circle_and_credits_the_member() {
    let f = setup();
    let id = create_full_circle(&f);
    let a = &f.members[0];
    assert!(!f.client.has_paid(&id, a));
    let before_member = f.token.balance(a);
    let before_contract = f.token.balance(&f.client.address);

    f.client
        .receive_transfer(&f.token.address, a, &CONTRIB, &id, &None);

    assert!(f.client.has_paid(&id, a), "the member is marked paid");
    assert_eq!(
        f.token.balance(a),
        before_member - CONTRIB,
        "exactly one contribution left the payer"
    );
    assert_eq!(
        f.token.balance(&f.client.address),
        before_contract + CONTRIB,
        "and arrived in the circle"
    );
}

#[test]
fn a_transfer_can_credit_another_member() {
    let f = setup();
    let id = create_full_circle(&f);
    let [a, b, _] = &f.members;
    let b_before = f.token.balance(b);

    f.client
        .receive_transfer(&f.token.address, a, &CONTRIB, &id, &Some(b.clone()));

    assert!(f.client.has_paid(&id, b), "the credited member is paid");
    assert!(!f.client.has_paid(&id, a), "the sender is not");
    assert_eq!(
        f.token.balance(b),
        b_before,
        "the credited member's balance is untouched"
    );
}

#[test]
fn the_received_event_names_the_token_and_amount() {
    let f = setup();
    let id = create_full_circle(&f);
    let a = &f.members[0];
    f.client
        .receive_transfer(&f.token.address, a, &CONTRIB, &id, &None);

    let event = |action: &str, data: soroban_sdk::Val| {
        let topics: soroban_sdk::Vec<soroban_sdk::Val> = soroban_sdk::vec![
            &f.env,
            symbol_short!("circle").into_val(&f.env),
            Symbol::new(&f.env, action).into_val(&f.env),
        ];
        (f.client.address.clone(), topics, data)
    };
    let e = &f.env;
    assert_eq!(
        f.env.events().all().filter_by_contract(&f.client.address),
        soroban_sdk::vec![
            e,
            event("contrib", (id, a.clone(), 0u32).into_val(e)),
            event(
                "received",
                (id, f.token.address.clone(), a.clone(), a.clone(), CONTRIB).into_val(e)
            ),
        ]
    );
}

#[test]
fn another_token_is_rejected_and_moves_nothing() {
    let f = setup();
    let id = create_full_circle(&f);
    let a = &f.members[0];
    let other = Address::generate(&f.env);
    let before = f.token.balance(a);

    let result = f
        .client
        .try_receive_transfer(&other, a, &CONTRIB, &id, &None);
    assert_eq!(failed_with(result), Some(Error::WrongToken));
    assert_eq!(f.token.balance(a), before);
    assert!(!f.client.has_paid(&id, a));
}

#[test]
fn the_wrong_amount_is_rejected_whether_too_small_or_too_large() {
    let f = setup();
    let id = create_full_circle(&f);
    let a = &f.members[0];
    let before = f.token.balance(a);

    for amount in [CONTRIB - 1, CONTRIB + 1, 0, -CONTRIB] {
        let result = f
            .client
            .try_receive_transfer(&f.token.address, a, &amount, &id, &None);
        assert_eq!(
            failed_with(result),
            Some(Error::WrongAmount),
            "amount {amount}"
        );
    }
    assert_eq!(f.token.balance(a), before, "nothing moved");
    assert!(!f.client.has_paid(&id, a));
}

#[test]
fn a_transfer_for_a_non_member_an_unknown_circle_or_a_second_payment_is_rejected() {
    let f = setup();
    let id = create_full_circle(&f);
    let a = &f.members[0];
    let stranger = funded_member(&f);

    let r = f
        .client
        .try_receive_transfer(&f.token.address, &stranger, &CONTRIB, &id, &None);
    assert_eq!(failed_with(r), Some(Error::NotMember));

    let r = f
        .client
        .try_receive_transfer(&f.token.address, a, &CONTRIB, &9999, &None);
    assert_eq!(failed_with(r), Some(Error::NotFound));

    f.client
        .receive_transfer(&f.token.address, a, &CONTRIB, &id, &None);
    let r = f
        .client
        .try_receive_transfer(&f.token.address, a, &CONTRIB, &id, &None);
    assert_eq!(failed_with(r), Some(Error::AlreadyPaid));
}

#[test]
fn a_paused_contract_refuses_transfers() {
    let f = setup();
    let id = create_full_circle(&f);
    let a = &f.members[0];
    f.client.set_paused(&true);
    let r = f
        .client
        .try_receive_transfer(&f.token.address, a, &CONTRIB, &id, &None);
    assert_eq!(failed_with(r), Some(Error::Paused));
}

#[test]
fn expected_contribution_says_what_to_send() {
    let f = setup();
    let id = create_full_circle(&f);
    let [a, b, _] = &f.members;

    assert_eq!(
        f.client.expected_contribution(&id, a),
        Some((f.token.address.clone(), CONTRIB))
    );

    f.client
        .receive_transfer(&f.token.address, a, &CONTRIB, &id, &None);
    assert_eq!(
        f.client.expected_contribution(&id, a),
        None,
        "already paid this cycle"
    );
    assert!(f.client.expected_contribution(&id, b).is_some());

    assert_eq!(
        f.client.expected_contribution(&id, &funded_member(&f)),
        None,
        "not a member"
    );
    assert_eq!(
        f.client.expected_contribution(&9999, a),
        None,
        "no such circle"
    );

    // A new cycle: everyone owes again.
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);
    assert!(f.client.expected_contribution(&id, a).is_some());
}

#[test]
fn only_the_sender_can_authorise_the_pull() {
    let f = setup();
    let id = create_full_circle(&f);
    let [a, b, _] = &f.members;

    // Credit `b`, paid by `a`: the call requires `a`'s authorisation, and not `b`'s.
    f.client
        .receive_transfer(&f.token.address, a, &CONTRIB, &id, &Some(b.clone()));

    let auths = f.env.auths();
    assert_eq!(auths.len(), 1, "one authorisation for the whole call");
    assert_eq!(&auths[0].0, a, "the payer authorised it");
    assert_ne!(&auths[0].0, b, "the credited member did not have to");
}
