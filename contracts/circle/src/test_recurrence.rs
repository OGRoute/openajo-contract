#![cfg(test)]

use crate::{
    errors::Error,
    test_utils::{params, setup},
    types::{CircleStatus, RecurringCircleParams},
};
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    vec, Address, Bytes, BytesN,
};

fn recurring_circle(f: &crate::test_utils::Fixture<'_>, auto_renew: bool) -> u32 {
    let [creator, second, third] = &f.members;
    let params = RecurringCircleParams {
        circle: params(&f.env, &f.token.address, 3),
        grace_secs: 0,
        meta: None,
        start_at: 0,
        auto_settle: false,
        randomize_order: false,
        keeper_reward_bps: 0,
        auto_renew,
    };
    let id = f.client.create_circle_with_recurrence(creator, &params);
    f.client.join(&id, second);
    f.client.join(&id, third);
    id
}

fn complete_three_member_circle(f: &crate::test_utils::Fixture<'_>, id: u32) {
    let keeper = Address::generate(&f.env);
    for _ in 0..3 {
        for member in &f.members {
            f.client.contribute(&id, member);
        }
        f.client.settle_cycle(&id, &keeper);
    }
}

#[test]
fn completed_recurring_circle_reuses_deposits_and_inherits_settings() {
    let f = setup();
    let id = recurring_circle(&f, true);
    let [alice, bob, carol] = &f.members;

    complete_three_member_circle(&f, id);

    assert_eq!(f.client.total_circles(), 2);
    let next = f.client.get_circle(&1);
    assert_eq!(next.status, CircleStatus::Active);
    assert_eq!(f.client.renewal_parent(&1), Some(id));
    assert!(f.client.is_auto_renewing(&1));
    assert_eq!(next.contribution, 100);
    assert_eq!(next.deposit, 150);
    assert_eq!(next.period_secs, 3_600);
    assert_eq!(
        f.client.get_members(&1),
        vec![&f.env, alice.clone(), bob.clone(), carol.clone()]
    );
    assert_eq!(f.client.get_member(&id, alice).deposit_remaining, 0);
    assert_eq!(f.client.get_member(&1, alice).deposit_remaining, 150);
    assert_eq!(f.rep.shared_circles(alice, bob), 2);
}

#[test]
fn successor_inherits_all_operational_parameters() {
    let f = setup();
    let [creator, second, third] = &f.members;
    let mut circle_params = params(&f.env, &f.token.address, 3);
    circle_params.max_misses = 2;
    circle_params.min_score = Some(0);
    circle_params.max_defaults = Some(0);
    circle_params.name = Bytes::from_slice(&f.env, b"weekly");
    circle_params.description = Some(Bytes::from_slice(&f.env, b"recurring group"));
    circle_params.join_deadline = Some(f.env.ledger().timestamp() + 10_000);
    let meta = BytesN::from_array(&f.env, &[5; 32]);
    let params = RecurringCircleParams {
        circle: circle_params,
        grace_secs: 300,
        meta: Some(meta.clone()),
        start_at: 0,
        auto_settle: true,
        randomize_order: false,
        keeper_reward_bps: 100,
        auto_renew: true,
    };
    let id = f.client.create_circle_with_recurrence(creator, &params);
    f.client.join(&id, second);
    f.client.join(&id, third);

    for _ in 0..3 {
        for member in &f.members {
            f.client.contribute(&id, member);
        }
    }

    let successor = f.client.get_circle(&1);
    assert_eq!(successor.grace_secs, 300);
    assert_eq!(successor.meta, Some(meta));
    assert!(successor.auto_settle);
    assert!(!successor.randomize_order);
    assert_eq!(successor.keeper_reward_bps, 100);
    assert_eq!(successor.max_misses, 2);
    assert_eq!(successor.min_score, Some(0));
    assert_eq!(successor.max_defaults, Some(0));
    assert_eq!(successor.name, Bytes::from_slice(&f.env, b"weekly"));
    assert_eq!(
        successor.description,
        Some(Bytes::from_slice(&f.env, b"recurring group"))
    );
    assert_eq!(successor.start_at, successor.started_at);
    assert_eq!(successor.join_deadline, None);
}

#[test]
fn opted_out_member_is_refunded_and_excluded_from_the_successor() {
    let f = setup();
    let id = recurring_circle(&f, true);
    let [alice, bob, carol] = &f.members;
    f.client.opt_out_of_renewal(&id, carol);

    complete_three_member_circle(&f, id);

    assert_eq!(f.client.total_circles(), 2);
    assert_eq!(f.client.get_circle(&1).size, 2);
    assert_eq!(
        f.client.get_members(&1),
        vec![&f.env, alice.clone(), bob.clone()]
    );
    assert_eq!(f.client.get_member(&id, carol).deposit_remaining, 0);
    assert_eq!(f.client.get_member(&1, alice).deposit_remaining, 150);
}

#[test]
fn renewal_is_skipped_when_a_candidate_lacks_a_full_deposit() {
    let f = setup();
    let id = recurring_circle(&f, true);
    let [alice, bob, carol] = &f.members;
    let keeper = Address::generate(&f.env);

    f.client.contribute(&id, alice);
    f.client.contribute(&id, bob);
    let deadline = f.client.cycle_deadline(&id);
    f.env
        .ledger()
        .with_mut(|ledger| ledger.timestamp = deadline + 1);
    f.client.settle_cycle(&id, &keeper);

    for _ in 0..2 {
        for member in &f.members {
            f.client.contribute(&id, member);
        }
        f.client.settle_cycle(&id, &keeper);
    }

    assert_eq!(f.client.total_circles(), 1);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);
    assert_eq!(f.client.get_member(&id, carol).deposit_remaining, 0);
}

#[test]
fn renewal_is_skipped_when_fewer_than_two_members_remain_opted_in() {
    let f = setup();
    let id = recurring_circle(&f, true);
    let [alice, bob, _] = &f.members;
    f.client.opt_out_of_renewal(&id, alice);
    f.client.opt_out_of_renewal(&id, bob);

    complete_three_member_circle(&f, id);

    assert_eq!(f.client.total_circles(), 1);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);
}

#[test]
fn forced_final_skip_uses_the_same_renewal_path() {
    let f = setup();
    let id = recurring_circle(&f, true);
    let keeper = Address::generate(&f.env);

    for _ in 0..2 {
        for member in &f.members {
            f.client.contribute(&id, member);
        }
        f.client.settle_cycle(&id, &keeper);
    }
    f.client.force_skip_cycle(&id);

    assert_eq!(f.client.total_circles(), 2);
    assert_eq!(f.client.renewal_parent(&1), Some(id));
}

#[test]
fn renewal_opt_out_requires_an_active_recurring_circle_and_member_auth() {
    let f = setup();
    let ordinary = crate::test_utils::create_full_circle(&f);
    let [alice, _, _] = &f.members;
    assert_eq!(
        f.client.try_opt_out_of_renewal(&ordinary, alice),
        Err(Ok(Error::BadStatus.into()))
    );

    let recurring = recurring_circle(&f, true);
    f.env.set_auths(&[]);
    assert!(f.client.try_opt_out_of_renewal(&recurring, alice).is_err());
}
