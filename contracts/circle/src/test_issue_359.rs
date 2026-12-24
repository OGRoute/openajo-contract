#![cfg(test)]

use crate::errors::Error;
use crate::test_utils::{params, setup};
use soroban_sdk::testutils::Ledger;

#[test]
fn early_contribute_for_rewards_member_until_configured_cutoff() {
    let f = setup();
    let [a, b, _c] = &f.members;
    f.client.fund_bonus_pool(&f.token.address, a, &20);

    let circle_params = params(&f.env, &f.token.address, 2);
    let id = f.client.create_circle_with_params(a, &circle_params);
    f.client.set_early_bonus(&id, a, &50, &1_000);
    f.client.join(&id, b);

    let started_at = f.client.get_circle(&id).started_at;
    f.env
        .ledger()
        .with_mut(|ledger| ledger.timestamp = started_at + 1_799);
    let a_before = f.token.balance(a);
    f.client.contribute_for(&id, b, a);
    assert_eq!(f.token.balance(a), a_before + 10);
    assert_eq!(f.client.get_bonus_pool(&f.token.address), 10);

    f.env
        .ledger()
        .with_mut(|ledger| ledger.timestamp = started_at + 1_800);
    let b_before = f.token.balance(b);
    f.client.contribute(&id, b);
    assert_eq!(f.token.balance(b), b_before - 100);
    assert_eq!(f.client.get_bonus_pool(&f.token.address), 10);
}

#[test]
fn insufficient_bonus_pool_reverts_contribution_atomically() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let circle_params = params(&f.env, &f.token.address, 2);
    let id = f.client.create_circle_with_params(a, &circle_params);
    f.client.set_early_bonus(&id, a, &50, &1_000);
    f.client.join(&id, b);

    let started_at = f.client.get_circle(&id).started_at;
    f.env
        .ledger()
        .with_mut(|ledger| ledger.timestamp = started_at + 1);
    let balance_before = f.token.balance(a);
    assert_eq!(
        f.client.try_contribute(&id, a),
        Err(Ok(Error::BonusPoolInsufficient.into()))
    );
    assert_eq!(f.token.balance(a), balance_before);
    assert!(!f.client.has_paid(&id, a));
}

#[test]
fn early_bonus_requires_valid_rates_and_can_be_withdrawn_by_admin() {
    let f = setup();
    let [a, b, _c] = &f.members;
    assert_eq!(
        f.client.try_fund_bonus_pool(&f.token.address, a, &0),
        Err(Ok(Error::BadParams.into()))
    );
    f.client.fund_bonus_pool(&f.token.address, a, &20);
    f.client.withdraw_bonus_pool(&f.token.address, b, &10);
    assert_eq!(f.client.get_bonus_pool(&f.token.address), 10);
    assert_eq!(f.token.balance(b), 1_010);

    let circle_params = params(&f.env, &f.token.address, 2);
    let id = f.client.create_circle_with_params(a, &circle_params);
    assert_eq!(
        f.client.try_set_early_bonus(&id, a, &0, &1_000),
        Err(Ok(Error::BadParams.into()))
    );
}
