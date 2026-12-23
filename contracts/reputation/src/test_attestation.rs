#![cfg(test)]

extern crate std;

use crate::{
    types::{AttestationPayload, ReputationAttestation},
    ReputationContract, ReputationContractClient,
};
use ed25519_dalek::{Signer, SigningKey};
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    xdr::ToXdr,
    Address, BytesN, Env,
};

fn setup() -> (Env, ReputationContractClient<'static>, Address, SigningKey) {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(ReputationContract, ());
    let client = ReputationContractClient::new(&env, &id);
    let admin = Address::generate(&env);
    let signing_key = SigningKey::from_bytes(&[7; 32]);
    client.initialize(&admin);
    client.set_attestor_key(&BytesN::from_array(
        &env,
        &signing_key.verifying_key().to_bytes(),
    ));
    (env, client, admin, signing_key)
}

fn sign_payload(env: &Env, key: &SigningKey, payload: &AttestationPayload) -> BytesN<64> {
    let message = payload.clone().to_xdr(env);
    let signature = key.sign(message.to_buffer::<256>().as_slice());
    BytesN::from_array(env, &signature.to_bytes())
}

#[test]
fn attestation_is_signed_and_verifiable_until_expiry() {
    let (env, client, _, key) = setup();
    env.ledger().with_mut(|ledger| ledger.timestamp = 1_000);
    let member = Address::generate(&env);
    let payload = client.attestation_payload(&member, &1_000);
    assert_eq!(payload.score, 0);
    assert_eq!(payload.expires_at, 87_400);

    let attestation = client.issue_attestation(&payload, &sign_payload(&env, &key, &payload));
    assert!(client.verify_attestation(&attestation));

    env.ledger().with_mut(|ledger| ledger.timestamp = 87_400);
    assert!(!client.verify_attestation(&attestation));
}

#[test]
fn attestation_expiry_is_configurable_and_payload_bound_to_contract() {
    let (env, client, _, key) = setup();
    client.set_attestation_ttl(&120);
    env.ledger().with_mut(|ledger| ledger.timestamp = 500);
    let member = Address::generate(&env);
    let payload = client.attestation_payload(&member, &500);
    assert_eq!(payload.expires_at, 620);

    let mut forged = payload.clone();
    forged.score = 1;
    let invalid = ReputationAttestation {
        payload: forged,
        signature: sign_payload(&env, &key, &payload),
    };
    assert!(client.try_verify_attestation(&invalid).is_err());
}

#[test]
fn stale_and_future_payloads_are_rejected() {
    let (env, client, _, key) = setup();
    client.set_attestation_ttl(&20);
    env.ledger().with_mut(|ledger| ledger.timestamp = 100);
    let member = Address::generate(&env);
    assert!(client.try_attestation_payload(&member, &101).is_err());
    assert!(client.try_attestation_payload(&member, &70).is_err());

    let payload = AttestationPayload {
        contract: client.address.clone(),
        member,
        score: 0,
        issued_at: 100,
        expires_at: 120,
    };
    let attestation = client.issue_attestation(&payload, &sign_payload(&env, &key, &payload));
    assert!(client.verify_attestation(&attestation));
}
