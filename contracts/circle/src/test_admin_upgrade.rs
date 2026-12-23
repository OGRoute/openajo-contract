#![cfg(test)]
//! Tests for #30 (admin-gated upgrade) and #32 (two-step admin transfer).

extern crate std;

use crate::errors::Error;
use crate::test_utils::setup;
use soroban_sdk::{
    symbol_short,
    testutils::{Address as _, Events},
    vec, Address, IntoVal, String, Symbol, Val, Vec,
};

mod v2 {
    use soroban_sdk::{contract, contractimpl, Env, String};

    #[contract]
    pub struct CircleV2;

    #[contractimpl]
    impl CircleV2 {
        pub fn version(env: Env) -> String {
            String::from_str(&env, "circle-v2")
        }
    }
}

// ---- #30: admin-gated upgrade ---------------------------------------------

#[test]
fn upgrade_emits_event_and_swaps_code() {
    let f = setup();
    let admin = f.client.get_config().admin;
    let new_wasm_hash = f.env.upload(v2::CircleV2);

    f.client.upgrade(&admin, &new_wasm_hash);

    let events = f.env.events().all().filter_by_contract(&f.client.address);
    let topics: Vec<Val> = vec![
        &f.env,
        symbol_short!("circle").into_val(&f.env),
        Symbol::new(&f.env, "upgrade").into_val(&f.env),
    ];
    let expected = vec![
        &f.env,
        (
            f.client.address.clone(),
            topics,
            new_wasm_hash.clone().into_val(&f.env),
        ),
    ];
    assert_eq!(events, expected);

    let upgraded = v2::CircleV2Client::new(&f.env, &f.client.address);
    assert_eq!(upgraded.version(), String::from_str(&f.env, "circle-v2"));
}

#[test]
#[should_panic]
fn non_admin_upgrade_panics() {
    let f = setup();
    let impostor = Address::generate(&f.env);
    let new_wasm_hash = f.env.upload(v2::CircleV2);

    // mock_all_auths satisfies require_auth; the stored-admin check must reject.
    f.client.upgrade(&impostor, &new_wasm_hash);
}

#[test]
fn upgrade_without_admin_auth_fails() {
    let f = setup();
    let admin = f.client.get_config().admin;
    let new_wasm_hash = f.env.upload(v2::CircleV2);
    f.env.set_auths(&[]);

    assert!(f.client.try_upgrade(&admin, &new_wasm_hash).is_err());
}

// ---- #32: two-step admin transfer -----------------------------------------

#[test]
fn propose_and_accept_admin_transfers_control() {
    let f = setup();
    let old_admin = f.client.get_config().admin;
    let new_admin = Address::generate(&f.env);

    f.client.propose_admin(&old_admin, &new_admin);

    let events = f.env.events().all().filter_by_contract(&f.client.address);
    let propose_topics: Vec<Val> = vec![
        &f.env,
        symbol_short!("circle").into_val(&f.env),
        Symbol::new(&f.env, "propose_admin").into_val(&f.env),
    ];
    let expected_propose = vec![
        &f.env,
        (
            f.client.address.clone(),
            propose_topics,
            new_admin.clone().into_val(&f.env),
        ),
    ];
    assert_eq!(events, expected_propose);

    // The old admin is still in control until acceptance.
    assert_eq!(f.client.get_config().admin, old_admin);

    f.client.accept_admin(&new_admin);

    let events = f.env.events().all().filter_by_contract(&f.client.address);
    let accept_topics: Vec<Val> = vec![
        &f.env,
        symbol_short!("circle").into_val(&f.env),
        Symbol::new(&f.env, "accept_admin").into_val(&f.env),
    ];
    let expected_accept = vec![
        &f.env,
        (
            f.client.address.clone(),
            accept_topics,
            new_admin.clone().into_val(&f.env),
        ),
    ];
    assert_eq!(events, expected_accept);
    assert_eq!(f.client.get_config().admin, new_admin);

    // The old admin no longer passes the stored-admin check.
    assert_eq!(
        f.client.try_propose_admin(&old_admin, &old_admin),
        Err(Ok(Error::NotAdmin.into()))
    );
}

#[test]
#[should_panic]
fn non_admin_propose_panics() {
    let f = setup();
    let impostor = Address::generate(&f.env);
    let new_admin = Address::generate(&f.env);

    f.client.propose_admin(&impostor, &new_admin);
}

#[test]
fn accept_without_proposal_fails_not_pending() {
    let f = setup();
    let stranger = Address::generate(&f.env);

    assert_eq!(
        f.client.try_accept_admin(&stranger),
        Err(Ok(Error::NotPendingAdmin.into()))
    );
}

#[test]
fn only_proposed_address_can_accept() {
    let f = setup();
    let admin = f.client.get_config().admin;
    let proposed = Address::generate(&f.env);
    let other = Address::generate(&f.env);

    f.client.propose_admin(&admin, &proposed);
    assert_eq!(
        f.client.try_accept_admin(&other),
        Err(Ok(Error::NotPendingAdmin.into()))
    );
    assert_eq!(f.client.get_config().admin, admin);

    f.client.accept_admin(&proposed);
    assert_eq!(f.client.get_config().admin, proposed);
}

#[test]
fn accept_without_auth_fails() {
    let f = setup();
    let admin = f.client.get_config().admin;
    let proposed = Address::generate(&f.env);
    f.client.propose_admin(&admin, &proposed);
    f.env.set_auths(&[]);

    assert!(f.client.try_accept_admin(&proposed).is_err());
}
