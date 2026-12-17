#![cfg(test)]

use crate::{errors::Error, CircleContract, CircleContractClient};
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    token::StellarAssetClient,
    Address, Env,
};

const CONTRIB: i128 = 100;
const DEPOSIT: i128 = 150;
const PERIOD: u64 = 3600;
const WINDOW: u64 = 600; // 10 minutes

struct Fixture<'a> {
    env: Env,
    client: CircleContractClient<'a>,
    token_addr: soroban_sdk::Address,
    members: [Address; 3],
}

fn setup<'a>() -> Fixture<'a> {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);

    let rep_id = env.register(reputation::ReputationContract, ());
    let rep = reputation::ReputationContractClient::new(&env, &rep_id);
    rep.initialize(&admin);

    let circle_id = env.register(CircleContract, ());
    let client = CircleContractClient::new(&env, &circle_id);
    client.initialize(&admin, &rep_id);
    rep.set_reporter(&admin, &circle_id, &true);

    let sac = env.register_stellar_asset_contract_v2(admin.clone());
    let token_addr = sac.address();
    let mint = StellarAssetClient::new(&env, &token_addr);

    let members = [
        Address::generate(&env),
        Address::generate(&env),
        Address::generate(&env),
    ];
    for m in members.iter() {
        mint.mint(m, &1_000);
    }

    Fixture {
        env,
        client,
        token_addr,
        members,
    }
}

fn create_circle_with_window(f: &Fixture, window: u64) -> u32 {
    let [a, b, c] = &f.members;
    let id = f.client.create_circle_dispute(
        a,
        &f.token_addr,
        &CONTRIB,
        &DEPOSIT,
        &3u32,
        &PERIOD,
        &0u64,
        &None,
        &0u64,
        &false,
        &false,
        &0u32,
        &window,
    );
    f.client.join(&id, b);
    f.client.join(&id, c);
    id
}

fn settle_cycle_0(f: &Fixture, id: u32) {
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, &f.members[0]);
}

#[test]
fn dispute_within_window_succeeds() {
    let f = setup();
    let id = create_circle_with_window(&f, WINDOW);
    settle_cycle_0(&f, id);
    // Dispute within window — should succeed.
    f.client.dispute_settlement(&id, &0u32, &f.members[1]);
}

#[test]
fn dispute_twice_reverts() {
    let f = setup();
    let id = create_circle_with_window(&f, WINDOW);
    settle_cycle_0(&f, id);

    f.client.dispute_settlement(&id, &0u32, &f.members[1]);
    // Second call should return AlreadyDisputed.
    assert_eq!(
        f.client.try_dispute_settlement(&id, &0u32, &f.members[1]),
        Err(Ok(Error::AlreadyDisputed.into()))
    );
}

#[test]
fn dispute_after_window_reverts() {
    let f = setup();
    let id = create_circle_with_window(&f, WINDOW);
    settle_cycle_0(&f, id);

    // Advance past the dispute window.
    f.env.ledger().with_mut(|l| {
        l.timestamp += WINDOW + 1;
    });
    assert_eq!(
        f.client.try_dispute_settlement(&id, &0u32, &f.members[1]),
        Err(Ok(Error::DisputeWindowClosed.into()))
    );
}

#[test]
fn dispute_no_window_reverts() {
    let f = setup();
    // window = 0 disables disputes.
    let id = create_circle_with_window(&f, 0);
    settle_cycle_0(&f, id);

    assert_eq!(
        f.client.try_dispute_settlement(&id, &0u32, &f.members[1]),
        Err(Ok(Error::DisputeWindowClosed.into()))
    );
}

#[test]
fn dispute_non_member_reverts() {
    let f = setup();
    let id = create_circle_with_window(&f, WINDOW);
    settle_cycle_0(&f, id);

    let outsider = Address::generate(&f.env);
    assert_eq!(
        f.client.try_dispute_settlement(&id, &0u32, &outsider),
        Err(Ok(Error::NotMember.into()))
    );
}
