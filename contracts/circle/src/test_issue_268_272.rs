#![cfg(test)]
//! Issue #268 (admin stall of a recoverable circle) and #272 (group circles).

use crate::test_utils::{create_full_circle, setup, CONTRIB, DEPOSIT, PERIOD};
use crate::types::CircleStatus;
use crate::RESUME_TIMELOCK_SECS;
use soroban_sdk::{testutils::Ledger, BytesN};

#[test]
fn stall_circle_moves_active_to_stalled_and_records_timestamp() {
    let f = setup();
    let id = create_full_circle(&f);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Active);

    f.env.ledger().with_mut(|l| l.timestamp = 5_000);
    f.client.stall_circle(&id);

    let circle = f.client.get_circle(&id);
    assert_eq!(circle.status, CircleStatus::Stalled);
    assert_eq!(circle.full_default_at, Some(5_000));
}

#[test]
fn resume_circle_reactivates_after_the_time_lock() {
    let f = setup();
    let id = create_full_circle(&f);
    f.env.ledger().with_mut(|l| l.timestamp = 5_000);
    f.client.stall_circle(&id);

    // After the 24 h time-lock the admin may resume it.
    f.env
        .ledger()
        .with_mut(|l| l.timestamp = 5_000 + RESUME_TIMELOCK_SECS + 1);
    f.client.resume_circle(&id);

    let circle = f.client.get_circle(&id);
    assert_eq!(circle.status, CircleStatus::Active);
    assert_eq!(circle.full_default_at, None);
}

#[test]
fn resume_before_the_time_lock_reverts() {
    let f = setup();
    let id = create_full_circle(&f);
    f.env.ledger().with_mut(|l| l.timestamp = 5_000);
    f.client.stall_circle(&id);

    // One second before the lock elapses.
    f.env
        .ledger()
        .with_mut(|l| l.timestamp = 5_000 + RESUME_TIMELOCK_SECS - 1);
    assert!(f.client.try_resume_circle(&id).is_err());
}

#[test]
fn stall_circle_on_non_active_reverts() {
    let f = setup();
    // An Open circle (not yet activated) cannot be stalled.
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
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Open);
    assert!(f.client.try_stall_circle(&id).is_err());
}

#[test]
fn create_circle_in_group_links_to_parent() {
    let f = setup();
    let parent = create_full_circle(&f);

    let [a, _b, _c] = &f.members;
    let child = f.client.create_circle_in_group(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &PERIOD,
        &None::<BytesN<32>>,
        &0u64,
        &false,
        &false,
        &0u32,
        &parent,
    );

    let circle = f.client.get_circle(&child);
    assert_eq!(circle.parent_circle_id, Some(parent));
    assert_eq!(circle.status, CircleStatus::Open);
    // A standalone circle has no parent.
    assert_eq!(f.client.get_circle(&parent).parent_circle_id, None);
}

#[test]
fn create_circle_in_group_with_unknown_parent_reverts() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    let missing_parent = 999u32;
    let res = f.client.try_create_circle_in_group(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &PERIOD,
        &None::<BytesN<32>>,
        &0u64,
        &false,
        &false,
        &0u32,
        &missing_parent,
    );
    assert!(res.is_err());
}
