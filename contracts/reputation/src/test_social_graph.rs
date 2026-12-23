#![cfg(test)]

extern crate std;

use crate::{errors::Error, ReputationContract, ReputationContractClient};
use soroban_sdk::{testutils::Address as _, vec, Address, Env};

#[test]
fn co_membership_is_bidirectional_and_idempotent_per_circle() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(ReputationContract, ());
    let client = ReputationContractClient::new(&env, &id);
    let admin = Address::generate(&env);
    let reporter = Address::generate(&env);
    let alice = Address::generate(&env);
    let bob = Address::generate(&env);
    let carol = Address::generate(&env);
    client.initialize(&admin);
    client.set_reporter(&admin, &reporter, &true);

    client.record_co_memberships(&reporter, &alice, &vec![&env, bob.clone()], &4);
    client.record_co_memberships(&reporter, &bob, &vec![&env, alice.clone()], &4);
    client.record_co_memberships(
        &reporter,
        &carol,
        &vec![&env, alice.clone(), bob.clone()],
        &4,
    );
    client.record_co_memberships(&reporter, &alice, &vec![&env, bob.clone()], &5);

    assert_eq!(
        client.get_co_members(&alice),
        vec![&env, bob.clone(), carol.clone()]
    );
    assert_eq!(
        client.get_co_members(&bob),
        vec![&env, alice.clone(), carol.clone()]
    );
    assert_eq!(client.shared_circles(&alice, &bob), 2);
    assert_eq!(client.shared_circles(&bob, &alice), 2);
    assert_eq!(client.shared_circles(&alice, &carol), 1);
}

#[test]
fn co_membership_rejects_self_links_and_untrusted_reporters() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(ReputationContract, ());
    let client = ReputationContractClient::new(&env, &id);
    let admin = Address::generate(&env);
    let member = Address::generate(&env);
    let rogue = Address::generate(&env);
    client.initialize(&admin);

    assert_eq!(
        client.try_record_co_memberships(&rogue, &member, &vec![&env, Address::generate(&env)], &1),
        Err(Ok(Error::NotReporter.into()))
    );
    let reporter = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    assert_eq!(
        client.try_record_co_memberships(&reporter, &member, &vec![&env, member.clone()], &1),
        Err(Ok(Error::SameCoMember.into()))
    );
}
