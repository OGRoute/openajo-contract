#![cfg(test)]
//! Coverage for #26 (refund events), #27 (late-contribution policy),
//! #28 (`set_token_allowed` wrapper) and #29 (pot-arithmetic overflow bounds).

extern crate std;

use crate::errors::Error;
use crate::test_utils::{params, setup, CONTRIB, DEPOSIT, PERIOD};
use soroban_sdk::testutils::{Events as _, Ledger};

// ---- #26: refund events ----------------------------------------------------

/// `cancel` emits one `refund` event per deposit actually returned.
#[test]
fn cancel_emits_one_refund_event_per_deposit() {
    let f = setup();
    let [a, b, _c] = &f.members;
    // Open (not full) size-3 circle: creator + one joiner, both with deposits.
    let p = params(&f.env, &f.token.address, 3);
    let id = f.client.create_circle_with_params(a, &p);
    f.client.join(&id, b);

    f.client.cancel(&id, a);

    // Count `refund` events (topics `["circle", "refund"]`) emitted by the
    // circle contract during `cancel`. The SDK exposes recorded events in XDR
    // form, so match on the second topic symbol.
    use soroban_sdk::xdr::{ContractEventBody, ScSymbol, ScVal};
    let refund_marker = ScVal::Symbol(ScSymbol("refund".try_into().unwrap()));
    let mut refunds = 0u32;
    for ev in f
        .env
        .events()
        .all()
        .filter_by_contract(&f.client.address)
        .events()
    {
        let ContractEventBody::V0(v0) = &ev.body;
        if v0.topics.last() == Some(&refund_marker) {
            refunds += 1;
        }
    }
    assert_eq!(refunds, 2, "one refund event per returned deposit");
}

// ---- #27: contributions around the cycle deadline --------------------------
//
// Policy (see docs/design/settlement.md): the payment window stays open as a
// grace mechanism until the cycle is actually settled, so a member who pays a
// moment late is not slashed merely because the keeper crank had not run yet.
// The window is still bounded — once `settle_cycle` runs, the member's cycle is
// closed and further payment for it is rejected.

#[test]
fn contribute_one_second_before_deadline_is_accepted() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let p = params(&f.env, &f.token.address, 2);
    let id = f.client.create_circle_with_params(a, &p);
    f.client.join(&id, b); // activates the circle

    let deadline = f.client.cycle_deadline(&id);
    f.env.ledger().with_mut(|l| l.timestamp = deadline - 1);
    // Creator was marked paid for cycle 0 on activation; a late joiner pays now.
    f.client.contribute(&id, b);
}

#[test]
fn contribute_one_second_after_deadline_is_accepted_as_grace() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let p = params(&f.env, &f.token.address, 2);
    let id = f.client.create_circle_with_params(a, &p);
    f.client.join(&id, b);

    let deadline = f.client.cycle_deadline(&id);
    f.env.ledger().with_mut(|l| l.timestamp = deadline + 1);
    // Accepted: paying within the grace window (deadline passed, not yet
    // settled) is the documented policy, not a slash.
    f.client.contribute(&id, b);
}

// ---- #28: set_token_allowed wrapper ----------------------------------------

#[test]
fn set_token_allowed_toggles_allow_list_membership() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    f.client.set_token_allowlist_enabled(&true);

    // Not listed yet: creation is rejected.
    let p = params(&f.env, &f.token.address, 2);
    assert_eq!(
        f.client.try_create_circle_with_params(a, &p),
        Err(Ok(Error::TokenNotAllowed.into()))
    );

    // `true` lists it: creation now succeeds.
    f.client.set_token_allowed(&f.token.address, &true);
    assert!(f.client.is_token_allowed(&f.token.address));
    let id = f.client.create_circle_with_params(a, &p);
    assert_eq!(f.client.get_circle(&id).token, f.token.address);

    // `false` removes it: creation is rejected again.
    f.client.set_token_allowed(&f.token.address, &false);
    assert!(!f.client.is_token_allowed(&f.token.address));
    assert_eq!(
        f.client.try_create_circle_with_params(a, &p),
        Err(Ok(Error::TokenNotAllowed.into()))
    );
}

// ---- #29: pot-arithmetic overflow bounds -----------------------------------

#[test]
fn create_circle_rejects_contribution_times_size_overflow() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    let mut p = params(&f.env, &f.token.address, 2);
    p.contribution = i128::MAX; // contribution * 2 overflows i128
    assert_eq!(
        f.client.try_create_circle_with_params(a, &p),
        Err(Ok(Error::BadParams.into()))
    );
}

#[test]
fn create_circle_rejects_deposit_plus_contribution_overflow() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    let mut p = params(&f.env, &f.token.address, 2);
    p.contribution = 1;
    p.deposit = i128::MAX; // deposit + contribution overflows i128
    assert_eq!(
        f.client.try_create_circle_with_params(a, &p),
        Err(Ok(Error::BadParams.into()))
    );
}

#[test]
fn create_circle_accepts_largest_non_overflowing_parameters() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    // contribution * size must fit and deposit + contribution must fit.
    let mut p = params(&f.env, &f.token.address, 2);
    p.contribution = i128::MAX / 2; // * 2 == i128::MAX - 1, fits
    p.deposit = 0;
    // Validation accepts it (no overflow); creation proceeds.
    let id = f.client.create_circle_with_params(a, &p);
    assert_eq!(f.client.get_circle(&id).contribution, i128::MAX / 2);
    // Silence unused-constant warnings for the fixture defaults.
    let _ = (CONTRIB, DEPOSIT, PERIOD);
}
