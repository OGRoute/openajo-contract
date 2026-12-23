#![cfg(test)]

extern crate std;

use crate::{errors::Error, types::ReputationTier, ReputationContract, ReputationContractClient};
use soroban_sdk::{
    symbol_short,
    testutils::{Address as _, Events as _},
    vec, Address, Bytes, Env, IntoVal, Symbol, Val, Vec,
};

#[test]
fn tiers_follow_configured_thresholds_and_emit_changes() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(ReputationContract, ());
    let client = ReputationContractClient::new(&env, &id);
    let admin = Address::generate(&env);
    let member = Address::generate(&env);
    client.initialize(&admin);

    client.correct(&member, &8, &2, &Bytes::new(&env));
    assert_eq!(client.get_tier(&member), ReputationTier::Silver);
    assert_eq!(client.get_tier_thresholds().silver, 7_000);
    assert_eq!(client.get_tier_thresholds().gold, 9_000);

    client.set_tier_thresholds(&8_500, &9_500);
    assert_eq!(client.get_tier(&member), ReputationTier::Bronze);
    assert_eq!(client.refresh_tier(&member), ReputationTier::Bronze);

    let topics: Vec<Val> = vec![
        &env,
        symbol_short!("rep").into_val(&env),
        Symbol::new(&env, "tier").into_val(&env),
    ];
    let expected = vec![
        &env,
        (
            id,
            topics,
            (
                member,
                ReputationTier::Silver,
                ReputationTier::Bronze,
                8_000u32,
            )
                .into_val(&env),
        ),
    ];
    assert_eq!(env.events().all(), expected);
}

#[test]
fn tier_thresholds_reject_equal_or_out_of_range_values() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(ReputationContract, ());
    let client = ReputationContractClient::new(&env, &id);
    let admin = Address::generate(&env);
    client.initialize(&admin);

    assert_eq!(
        client.try_set_tier_thresholds(&7_000, &7_000),
        Err(Ok(Error::InvalidTierThresholds.into()))
    );
    assert_eq!(
        client.try_set_tier_thresholds(&7_000, &10_001),
        Err(Ok(Error::InvalidTierThresholds.into()))
    );
}

#[test]
fn a_new_member_defaults_to_bronze() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(ReputationContract, ());
    let client = ReputationContractClient::new(&env, &id);
    let admin = Address::generate(&env);
    client.initialize(&admin);
    assert_eq!(
        client.get_tier(&Address::generate(&env)),
        ReputationTier::Bronze
    );
}
