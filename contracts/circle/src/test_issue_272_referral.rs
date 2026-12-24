#![cfg(test)]
//! Issue #272: referral payouts. A member who joins via `join_with_referrer`
//! sends a configurable fraction of their pot to their referrer at payout.

use crate::test_utils::{setup, CONTRIB, DEPOSIT, PERIOD};
use soroban_sdk::{testutils::Address as _, Address};

#[test]
fn referrer_receives_a_cut_of_the_referred_members_payout() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let referrer = Address::generate(&f.env);

    // 10 % referral rate.
    f.client.set_referral_bps(&1_000);

    // 2-member circle: a is paid cycle 0, b (referred) is paid cycle 1.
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
    f.client.join_with_referrer(&id, b, &referrer);

    // Cycle 0: both contribute, a is paid (a has no referrer).
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    f.client.settle_cycle(&id, a);
    assert_eq!(
        f.token.balance(&referrer),
        0,
        "no referral for unreferred a"
    );

    // Cycle 1: both contribute, b is paid and the referrer gets its cut.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    f.client.settle_cycle(&id, a);

    // Pot for b's cycle = 2 * 100 = 200; 10 % = 20 to the referrer.
    assert_eq!(f.token.balance(&referrer), 20);
    crate::test_utils::assert_balance_invariant(&f, id);
}

#[test]
fn no_referral_when_rate_is_zero() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let referrer = Address::generate(&f.env);
    // referral_bps defaults to 0.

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
    f.client.join_with_referrer(&id, b, &referrer);

    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    f.client.settle_cycle(&id, a);
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    f.client.settle_cycle(&id, a);

    assert_eq!(f.token.balance(&referrer), 0);
}

#[test]
fn set_referral_bps_above_one_hundred_percent_reverts() {
    let f = setup();
    assert!(f.client.try_set_referral_bps(&10_001).is_err());
    // The boundary (exactly 100 %) is allowed.
    f.client.set_referral_bps(&10_000);
}
