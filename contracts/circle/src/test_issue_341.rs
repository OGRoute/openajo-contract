#![cfg(test)]
//! #341: anchor deposits. An allowed anchor announces that a member is paying
//! in fiat, then funds the contribution on-chain when that completes.

use crate::errors::Error;
use crate::test_utils::{create_full_circle, funded_member, params, setup, Fixture, CONTRIB};
use crate::types::AnchorDepositStatus;
use crate::{MAX_ANCHOR_TIMEOUT_SECS, MIN_ANCHOR_TIMEOUT_SECS};
use soroban_sdk::testutils::{Address as _, Ledger};
use soroban_sdk::{Address, BytesN};

fn failed_with<T, C, I>(
    result: Result<Result<T, C>, Result<soroban_sdk::Error, I>>,
) -> Option<Error> {
    match result {
        Err(Ok(e)) => Error::try_from(e).ok(),
        _ => None,
    }
}

fn reference(f: &Fixture, n: u8) -> BytesN<32> {
    BytesN::from_array(&f.env, &[n; 32])
}

/// A funded address the admin has allowed as an anchor.
fn anchor(f: &Fixture) -> Address {
    let a = funded_member(f);
    f.client.set_anchor(&a, &true);
    a
}

fn set_time(f: &Fixture, t: u64) {
    f.env.ledger().with_mut(|l| l.timestamp = t);
}

#[test]
fn the_admin_allows_and_removes_anchors() {
    let f = setup();
    let a = Address::generate(&f.env);
    assert!(!f.client.is_anchor(&a));
    f.client.set_anchor(&a, &true);
    assert!(f.client.is_anchor(&a));
    f.client.set_anchor(&a, &false);
    assert!(!f.client.is_anchor(&a));
}

#[test]
fn a_deposit_is_opened_then_confirmed_and_credits_the_member() {
    let f = setup();
    let id = create_full_circle(&f);
    let member = &f.members[1];
    let anchor = anchor(&f);
    let r = reference(&f, 7);
    let now = f.env.ledger().timestamp();

    f.client.open_anchor_deposit(&anchor, &id, member, &r, &600);
    let pending = f.client.get_anchor_deposit(&r);
    assert_eq!(pending.status, AnchorDepositStatus::Pending);
    assert_eq!(
        (
            pending.anchor.clone(),
            pending.circle_id,
            pending.member.clone(),
            pending.amount
        ),
        (anchor.clone(), id, member.clone(), CONTRIB)
    );
    assert_eq!((pending.opened_at, pending.expires_at), (now, now + 600));
    assert!(
        !f.client.has_paid(&id, member),
        "opening a deposit credits nothing"
    );

    let (anchor_before, member_before, contract_before) = (
        f.token.balance(&anchor),
        f.token.balance(member),
        f.token.balance(&f.client.address),
    );
    f.client.confirm_anchor_deposit(&anchor, &r);

    assert!(f.client.has_paid(&id, member), "credited on confirmation");
    assert_eq!(
        f.token.balance(&anchor),
        anchor_before - CONTRIB,
        "the anchor funded it"
    );
    assert_eq!(
        f.token.balance(member),
        member_before,
        "the member's own balance is untouched"
    );
    assert_eq!(
        f.token.balance(&f.client.address),
        contract_before + CONTRIB
    );
    assert_eq!(
        f.client.get_anchor_deposit(&r).status,
        AnchorDepositStatus::Confirmed
    );
}

#[test]
fn nothing_is_held_while_a_deposit_is_pending() {
    let f = setup();
    let id = create_full_circle(&f);
    let anchor = anchor(&f);
    let (anchor_before, contract_before) =
        (f.token.balance(&anchor), f.token.balance(&f.client.address));

    f.client
        .open_anchor_deposit(&anchor, &id, &f.members[0], &reference(&f, 1), &600);

    assert_eq!(f.token.balance(&anchor), anchor_before);
    assert_eq!(f.token.balance(&f.client.address), contract_before);
}

#[test]
fn an_address_that_is_not_an_allowed_anchor_cannot_open_a_deposit() {
    let f = setup();
    let id = create_full_circle(&f);
    let stranger = funded_member(&f);
    let r =
        f.client
            .try_open_anchor_deposit(&stranger, &id, &f.members[0], &reference(&f, 1), &600);
    assert_eq!(failed_with(r), Some(Error::NotAnchor));
}

#[test]
fn a_deposit_that_times_out_cannot_be_confirmed_and_can_be_expired_by_anyone() {
    let f = setup();
    let id = create_full_circle(&f);
    let member = &f.members[0];
    let anchor = anchor(&f);
    let r = reference(&f, 3);
    let t0 = f.env.ledger().timestamp();
    f.client.open_anchor_deposit(&anchor, &id, member, &r, &600);
    let anchor_before = f.token.balance(&anchor);

    // Too early to expire; the last second is still confirmable.
    set_time(&f, t0 + 600);
    assert_eq!(
        failed_with(f.client.try_expire_anchor_deposit(&r)),
        Some(Error::AnchorDepositNotExpired)
    );

    set_time(&f, t0 + 601);
    assert_eq!(
        failed_with(f.client.try_confirm_anchor_deposit(&anchor, &r)),
        Some(Error::AnchorDepositExpired),
        "a late confirmation is refused"
    );

    f.client.expire_anchor_deposit(&r);
    assert_eq!(
        f.client.get_anchor_deposit(&r).status,
        AnchorDepositStatus::Expired
    );
    assert!(!f.client.has_paid(&id, member), "nobody was credited");
    assert_eq!(
        f.token.balance(&anchor),
        anchor_before,
        "and nothing was taken, so nothing needs refunding"
    );

    // Closed means closed.
    assert_eq!(
        failed_with(f.client.try_expire_anchor_deposit(&r)),
        Some(Error::AnchorDepositClosed)
    );
    assert_eq!(
        failed_with(f.client.try_confirm_anchor_deposit(&anchor, &r)),
        Some(Error::AnchorDepositClosed)
    );
}

#[test]
fn the_last_second_of_a_deposit_can_still_be_confirmed() {
    let f = setup();
    let id = create_full_circle(&f);
    let anchor = anchor(&f);
    let r = reference(&f, 4);
    let t0 = f.env.ledger().timestamp();
    f.client
        .open_anchor_deposit(&anchor, &id, &f.members[0], &r, &600);
    set_time(&f, t0 + 600);
    f.client.confirm_anchor_deposit(&anchor, &r);
    assert!(f.client.has_paid(&id, &f.members[0]));
}

#[test]
fn a_deposit_confirms_once_and_a_reference_is_not_reused() {
    let f = setup();
    let id = create_full_circle(&f);
    let anchor = anchor(&f);
    let r = reference(&f, 5);
    f.client
        .open_anchor_deposit(&anchor, &id, &f.members[0], &r, &600);

    assert_eq!(
        failed_with(
            f.client
                .try_open_anchor_deposit(&anchor, &id, &f.members[1], &r, &600)
        ),
        Some(Error::AnchorDepositExists)
    );
    f.client.confirm_anchor_deposit(&anchor, &r);
    let balance = f.token.balance(&anchor);
    assert_eq!(
        failed_with(f.client.try_confirm_anchor_deposit(&anchor, &r)),
        Some(Error::AnchorDepositClosed),
        "a replayed confirmation does not pay twice"
    );
    assert_eq!(f.token.balance(&anchor), balance);
    // Even a confirmed reference cannot be opened again.
    assert_eq!(
        failed_with(
            f.client
                .try_open_anchor_deposit(&anchor, &id, &f.members[1], &r, &600)
        ),
        Some(Error::AnchorDepositExists)
    );
}

#[test]
fn only_the_anchor_that_opened_a_deposit_can_confirm_it() {
    let f = setup();
    let id = create_full_circle(&f);
    let first = anchor(&f);
    let second = anchor(&f);
    let r = reference(&f, 6);
    f.client
        .open_anchor_deposit(&first, &id, &f.members[0], &r, &600);

    assert_eq!(
        failed_with(f.client.try_confirm_anchor_deposit(&second, &r)),
        Some(Error::NotAnchor)
    );
    assert!(!f.client.has_paid(&id, &f.members[0]));
}

#[test]
fn removing_an_anchor_stops_its_pending_deposits() {
    let f = setup();
    let id = create_full_circle(&f);
    let anchor = anchor(&f);
    let r = reference(&f, 8);
    f.client
        .open_anchor_deposit(&anchor, &id, &f.members[0], &r, &600);

    f.client.set_anchor(&anchor, &false);
    assert_eq!(
        failed_with(f.client.try_confirm_anchor_deposit(&anchor, &r)),
        Some(Error::NotAnchor)
    );
}

#[test]
fn a_member_who_paid_another_way_is_not_charged_twice() {
    let f = setup();
    let id = create_full_circle(&f);
    let member = &f.members[0];
    let anchor = anchor(&f);
    let r = reference(&f, 9);
    f.client.open_anchor_deposit(&anchor, &id, member, &r, &600);

    f.client.contribute(&id, member);
    let balance = f.token.balance(&anchor);
    assert_eq!(
        failed_with(f.client.try_confirm_anchor_deposit(&anchor, &r)),
        Some(Error::AlreadyPaid)
    );
    assert_eq!(
        f.token.balance(&anchor),
        balance,
        "the anchor was not charged"
    );
    assert_eq!(
        f.client.get_anchor_deposit(&r).status,
        AnchorDepositStatus::Pending,
        "the failed confirmation changed nothing"
    );
}

#[test]
fn the_timeout_must_be_within_bounds() {
    let f = setup();
    let id = create_full_circle(&f);
    let anchor = anchor(&f);
    for (n, secs) in [
        (1, MIN_ANCHOR_TIMEOUT_SECS - 1),
        (2, 0),
        (3, MAX_ANCHOR_TIMEOUT_SECS + 1),
    ] {
        assert_eq!(
            failed_with(f.client.try_open_anchor_deposit(
                &anchor,
                &id,
                &f.members[0],
                &reference(&f, n),
                &secs
            )),
            Some(Error::BadParams),
            "{secs}s"
        );
    }
    for (n, secs) in [(4, MIN_ANCHOR_TIMEOUT_SECS), (5, MAX_ANCHOR_TIMEOUT_SECS)] {
        f.client
            .open_anchor_deposit(&anchor, &id, &f.members[0], &reference(&f, n), &secs);
    }
}

#[test]
fn deposits_need_an_active_circle_and_a_member() {
    let f = setup();
    let anchor = anchor(&f);

    // An Open circle (one member of three) is not contributing yet.
    let open = f
        .client
        .create_circle_with_params(&f.members[0], &params(&f.env, &f.token.address, 3));
    assert_eq!(
        failed_with(f.client.try_open_anchor_deposit(
            &anchor,
            &open,
            &f.members[0],
            &reference(&f, 1),
            &600
        )),
        Some(Error::BadStatus)
    );

    let id = create_full_circle(&f);
    let stranger = funded_member(&f);
    assert_eq!(
        failed_with(f.client.try_open_anchor_deposit(
            &anchor,
            &id,
            &stranger,
            &reference(&f, 2),
            &600
        )),
        Some(Error::NotMember)
    );
    assert_eq!(
        failed_with(f.client.try_open_anchor_deposit(
            &anchor,
            &9999,
            &f.members[0],
            &reference(&f, 3),
            &600
        )),
        Some(Error::NotFound)
    );
}

#[test]
fn an_unknown_reference_is_not_found() {
    let f = setup();
    let anchor = anchor(&f);
    assert_eq!(
        failed_with(f.client.try_get_anchor_deposit(&reference(&f, 1))),
        Some(Error::AnchorDepositNotFound)
    );
    assert_eq!(
        failed_with(
            f.client
                .try_confirm_anchor_deposit(&anchor, &reference(&f, 1))
        ),
        Some(Error::AnchorDepositNotFound)
    );
    assert_eq!(
        failed_with(f.client.try_expire_anchor_deposit(&reference(&f, 1))),
        Some(Error::AnchorDepositNotFound)
    );
}

#[test]
fn a_paused_contract_takes_no_new_deposits() {
    let f = setup();
    let id = create_full_circle(&f);
    let anchor = anchor(&f);
    f.client.set_paused(&true);
    assert_eq!(
        failed_with(f.client.try_open_anchor_deposit(
            &anchor,
            &id,
            &f.members[0],
            &reference(&f, 1),
            &600
        )),
        Some(Error::Paused)
    );
}

#[test]
fn confirming_requires_the_anchors_own_authorisation() {
    let f = setup();
    let id = create_full_circle(&f);
    let anchor = anchor(&f);
    let r = reference(&f, 1);
    f.client
        .open_anchor_deposit(&anchor, &id, &f.members[0], &r, &600);

    f.client.confirm_anchor_deposit(&anchor, &r);
    let auths = f.env.auths();
    assert_eq!(auths.len(), 1);
    assert_eq!(
        auths[0].0, anchor,
        "the anchor authorised the call; the member did not have to"
    );
}
