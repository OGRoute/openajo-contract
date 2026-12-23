#![cfg(test)]
//! Tests for the cross-contract score gate (#263), configurable-fee
//! accounting (#261) and the token allow-list (#260).

extern crate std;

use crate::errors::Error;
use crate::test_utils::{create_full_circle, params, setup};
use soroban_sdk::testutils::Address as _;
use soroban_sdk::Address;

// ---- #263: min_score join gate --------------------------------------------

/// Give `member` completions through the circle contract (the fixture's
/// authorized reporter) so they build a reputation score.
fn award_completions(f: &crate::test_utils::Fixture, member: &Address, n: u32) {
    for _ in 0..n {
        f.rep.report_completion(&f.client.address, member, &0u64);
    }
}

#[test]
fn join_allows_member_meeting_min_score() {
    let f = setup();
    let [a, b, _c] = &f.members;
    // b has a perfect score (1 completion -> 100).
    award_completions(&f, b, 1);

    let mut p = params(&f.env, &f.token.address, 2);
    p.min_score = Some(100);
    let id = f.client.create_circle_with_params(a, &p);

    f.client.join(&id, b);
    assert!(f.client.is_member(&id, b));
}

#[test]
fn join_reverts_when_score_below_min() {
    let f = setup();
    let [a, b, _c] = &f.members;
    // b: 1 completion + 1 default -> score 50.
    f.rep.report_completion(&f.client.address, b, &0u64);
    f.rep.report_default(&f.client.address, b, &0u64);

    let mut p = params(&f.env, &f.token.address, 2);
    p.min_score = Some(80);
    let id = f.client.create_circle_with_params(a, &p);

    assert_eq!(
        f.client.try_join(&id, b),
        Err(Ok(Error::ScoreTooLow.into()))
    );
    assert!(!f.client.is_member(&id, b));
}

#[test]
fn join_without_min_score_allows_anyone() {
    let f = setup();
    let [a, b, _c] = &f.members;
    // b has no history (score 0), but the circle sets no gate.
    let p = params(&f.env, &f.token.address, 2); // min_score: None
    let id = f.client.create_circle_with_params(a, &p);

    f.client.join(&id, b);
    assert!(f.client.is_member(&id, b));
}

// ---- #261: cumulative protocol fee accounting -----------------------------

#[test]
fn total_fees_accumulate_across_settlements_and_reset_on_withdraw() {
    let f = setup();
    let fee_recipient = Address::generate(&f.env);
    // 10 % fee on every settled pot.
    f.client.set_fee(&1_000, &fee_recipient);

    let id = create_full_circle(&f);
    assert_eq!(f.client.get_total_fees_collected(), 0);

    // Three cycles, each with all three members paying: pot = 300, fee = 30.
    for expected in [30i128, 60, 90] {
        for m in f.members.iter() {
            f.client.contribute(&id, m);
        }
        f.client.settle_cycle(&id, &f.members[0]);
        crate::test_utils::assert_balance_invariant(&f, id);
        assert_eq!(f.client.get_total_fees_collected(), expected);
    }
    // Fees were streamed to the recipient as they accrued.
    assert_eq!(f.token.balance(&fee_recipient), 90);

    // Admin withdrawal returns the running total and resets the counter.
    let withdrawn = f.client.withdraw_fees();
    assert_eq!(withdrawn, 90);
    assert_eq!(f.client.get_total_fees_collected(), 0);
}

#[test]
fn no_fee_configured_records_zero_total() {
    let f = setup();
    let id = create_full_circle(&f);
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, &f.members[0]);
    crate::test_utils::assert_balance_invariant(&f, id);
    assert_eq!(f.client.get_total_fees_collected(), 0);
}

// ---- #260: token allow-list -----------------------------------------------

#[test]
fn create_circle_reverts_for_unlisted_token_when_enabled() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    f.client.set_token_allowlist_enabled(&true);

    let p = params(&f.env, &f.token.address, 2);
    assert_eq!(
        f.client.try_create_circle_with_params(a, &p),
        Err(Ok(Error::TokenNotAllowed.into()))
    );
}

#[test]
fn create_circle_succeeds_for_listed_token() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    f.client.set_token_allowlist_enabled(&true);
    f.client.add_token_allowlist(&f.token.address);
    assert!(f.client.is_token_allowed(&f.token.address));

    let p = params(&f.env, &f.token.address, 2);
    let id = f.client.create_circle_with_params(a, &p);
    assert_eq!(f.client.get_circle(&id).token, f.token.address);
}

#[test]
fn disabling_allowlist_allows_any_token() {
    let f = setup();
    let [a, _b, _c] = &f.members;

    // Enable + add, then remove + disable: any token is accepted again.
    f.client.set_token_allowlist_enabled(&true);
    f.client.add_token_allowlist(&f.token.address);
    f.client.remove_token_allowlist(&f.token.address);
    assert!(!f.client.is_token_allowed(&f.token.address));
    f.client.set_token_allowlist_enabled(&false);
    assert!(!f.client.token_allowlist_enabled());

    let p = params(&f.env, &f.token.address, 2);
    let id = f.client.create_circle_with_params(a, &p);
    assert_eq!(f.client.get_circle(&id).token, f.token.address);
}
