#![cfg(test)]

extern crate std;

use crate::{
    errors::Error,
    types::{Outcome, Reputation, ReputationRecord, ReputationTier},
    ReputationContract, ReputationContractClient,
};
use soroban_sdk::{
    symbol_short,
    testutils::{
        storage::Persistent as _, Address as _, AuthorizedFunction, AuthorizedInvocation, Events,
        Ledger,
    },
    vec, Address, Bytes, Env, IntoVal, String, Symbol, Val, Vec,
};

/// Circle id used as the report context in tests.
const CTX: u64 = 7;

fn setup() -> (Env, ReputationContractClient<'static>, Address) {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(ReputationContract, ());
    let client = ReputationContractClient::new(&env, &id);
    let admin = Address::generate(&env);
    client.initialize(&admin);
    (env, client, admin)
}

/// Returns `Reputation` with both timestamp fields set to `None`.
fn rep(completed: u32, defaulted: u32) -> Reputation {
    Reputation {
        completed,
        defaulted,
        last_completed_at: None,
        last_defaulted_at: None,
    }
}

#[test]
fn reports_increment_counts() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    client.report_completion(&reporter, &member, &CTX);
    client.report_completion(&reporter, &member, &CTX);
    client.report_default(&reporter, &member, &CTX);

    let r = client.get_reputation(&member);
    assert_eq!(r.completed, 2);
    assert_eq!(r.defaulted, 1);
}

#[test]
fn unknown_member_reads_zero() {
    let (env, client, _) = setup();
    let stranger = Address::generate(&env);
    assert_eq!(client.get_reputation(&stranger), rep(0, 0));
}

#[test]
#[should_panic]
fn initialize_twice_panics() {
    let (env, client, _) = setup();
    let other = Address::generate(&env);
    client.initialize(&other);
}

#[test]
#[should_panic]
fn unauthorized_reporter_panics() {
    let (env, client, _) = setup();
    let rogue = Address::generate(&env);
    let member = Address::generate(&env);
    client.report_completion(&rogue, &member, &CTX);
}

#[test]
#[should_panic]
fn revoked_reporter_panics() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    client.set_reporter(&admin, &reporter, &false);
    client.report_default(&reporter, &member, &CTX);
}

#[test]
#[should_panic]
fn non_admin_set_reporter_panics() {
    let (env, client, _) = setup();
    let impostor = Address::generate(&env);
    let reporter = Address::generate(&env);
    // mock_all_auths passes the signature check; the stored-admin check must
    // still reject an address that is not the admin.
    client.set_reporter(&impostor, &reporter, &true);
}

// ---- Record semantics -----------------------------------------------------

#[test]
fn two_reporters_write_to_one_record() {
    let (env, client, admin) = setup();
    let first = Address::generate(&env);
    let second = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &first, &true);
    client.set_reporter(&admin, &second, &true);

    client.report_completion(&first, &member, &CTX);
    client.report_completion(&second, &member, &CTX);
    client.report_default(&second, &member, &CTX);

    let r = client.get_reputation(&member);
    assert_eq!(r.completed, 2);
    assert_eq!(r.defaulted, 1);
}

#[test]
fn revoking_a_reporter_keeps_what_it_already_wrote() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    client.report_completion(&reporter, &member, &CTX);

    client.set_reporter(&admin, &reporter, &false);

    // Revocation is forward-only: it stops future writes without rewriting
    // history.
    let r = client.get_reputation(&member);
    assert_eq!(r.completed, 1);
    assert_eq!(r.defaulted, 0);
}

#[test]
fn records_are_kept_per_member() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let good = Address::generate(&env);
    let bad = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    client.report_completion(&reporter, &good, &CTX);
    client.report_default(&reporter, &bad, &CTX);

    let rg = client.get_reputation(&good);
    assert_eq!(rg.completed, 1);
    assert_eq!(rg.defaulted, 0);

    let rb = client.get_reputation(&bad);
    assert_eq!(rb.completed, 0);
    assert_eq!(rb.defaulted, 1);
}

// ---- Authorization --------------------------------------------------------

/// The single top-level authorisation `signer` gives for `fn_name(args)` on
/// the reputation contract.
fn expected_auth(
    client: &ReputationContractClient,
    signer: &Address,
    fn_name: &str,
    args: Vec<Val>,
) -> std::vec::Vec<(Address, AuthorizedInvocation)> {
    std::vec![(
        signer.clone(),
        AuthorizedInvocation {
            function: AuthorizedFunction::Contract((
                client.address.clone(),
                Symbol::new(&client.env, fn_name),
                args,
            )),
            sub_invocations: std::vec![],
        },
    )]
}

#[test]
fn set_reporter_requires_admin_auth() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    assert_eq!(
        env.auths(),
        expected_auth(
            &client,
            &admin,
            "set_reporter",
            (admin.clone(), reporter.clone(), true).into_val(&env),
        )
    );
}

#[test]
fn report_completion_requires_reporter_auth() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    client.report_completion(&reporter, &member, &CTX);
    assert_eq!(
        env.auths(),
        expected_auth(
            &client,
            &reporter,
            "report_completion",
            (reporter.clone(), member.clone(), CTX).into_val(&env),
        )
    );
}

#[test]
fn report_default_requires_reporter_auth() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    client.report_default(&reporter, &member, &CTX);
    assert_eq!(
        env.auths(),
        expected_auth(
            &client,
            &reporter,
            "report_default",
            (reporter.clone(), member.clone(), CTX).into_val(&env),
        )
    );
}

#[test]
fn set_reporter_without_admin_auth_fails() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    env.set_auths(&[]);
    assert!(client.try_set_reporter(&admin, &reporter, &true).is_err());
}

#[test]
fn report_completion_without_reporter_auth_fails() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    env.set_auths(&[]);
    assert!(client
        .try_report_completion(&reporter, &member, &CTX)
        .is_err());
    assert_eq!(client.get_reputation(&member).completed, 0);
}

#[test]
fn report_default_without_reporter_auth_fails() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    env.set_auths(&[]);
    assert!(client.try_report_default(&reporter, &member, &CTX).is_err());
    assert_eq!(client.get_reputation(&member).defaulted, 0);
}

#[test]
fn unlisted_reporter_with_auth_fails_not_reporter() {
    let (env, client, _) = setup();
    let rogue = Address::generate(&env);
    let member = Address::generate(&env);
    assert_eq!(
        client.try_report_default(&rogue, &member, &CTX),
        Err(Ok(Error::NotReporter.into()))
    );
}

// ---- Counter overflow (#106) ----------------------------------------------

/// Writes `rep` straight into the member's record via `RepV2`, bypassing the
/// reporter path so a test can start from a counter near `u32::MAX`.
fn seed(env: &Env, client: &ReputationContractClient, member: &Address, rep: &Reputation) {
    env.as_contract(&client.address, || {
        env.storage()
            .persistent()
            .set(&crate::types::DataKey::RepV2(member.clone()), rep);
    });
}

#[test]
fn completed_counter_overflow_panics_and_keeps_record() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    seed(&env, &client, &member, &rep(u32::MAX - 1, 7));

    client.report_completion(&reporter, &member, &CTX);
    assert_eq!(client.get_reputation(&member).completed, u32::MAX);

    assert!(client
        .try_report_completion(&reporter, &member, &CTX)
        .is_err());
    let r = client.get_reputation(&member);
    assert_eq!(r.completed, u32::MAX);
    assert_eq!(r.defaulted, 7);
}

#[test]
fn defaulted_counter_overflow_panics_and_keeps_record() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    seed(&env, &client, &member, &rep(3, u32::MAX));

    assert!(client.try_report_default(&reporter, &member, &CTX).is_err());
    let r = client.get_reputation(&member);
    assert_eq!(r.completed, 3);
    assert_eq!(r.defaulted, u32::MAX);

    client.report_completion(&reporter, &member, &CTX);
    assert_eq!(client.get_reputation(&member).completed, 4);
}

#[test]
#[should_panic(expected = "overflow")]
fn completed_counter_overflow_is_an_arithmetic_panic() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    seed(&env, &client, &member, &rep(u32::MAX, 0));
    client.report_completion(&reporter, &member, &CTX);
}

// ---- Events and long-lived history (#74, #76, #77) ------------------------

#[test]
fn initialize_emits_init_event_with_admin() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(ReputationContract, ());
    let client = ReputationContractClient::new(&env, &id);
    let admin = Address::generate(&env);
    client.initialize(&admin);

    let topics: Vec<Val> = vec![
        &env,
        symbol_short!("rep").into_val(&env),
        symbol_short!("init").into_val(&env),
    ];
    let expected = vec![&env, (id.clone(), topics, admin.into_val(&env))];
    assert_eq!(env.events().all(), expected);
}

#[test]
fn outcome_events_carry_the_circle_context() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    client.report_completion(&reporter, &member, &42);
    let tier_topics: Vec<Val> = vec![
        &env,
        symbol_short!("rep").into_val(&env),
        symbol_short!("tier").into_val(&env),
    ];
    let completion_topics: Vec<Val> = vec![
        &env,
        symbol_short!("rep").into_val(&env),
        symbol_short!("complete").into_val(&env),
    ];
    let expected = vec![
        &env,
        (
            client.address.clone(),
            tier_topics,
            (
                member.clone(),
                ReputationTier::Bronze,
                ReputationTier::Gold,
                10_000u32,
            )
                .into_val(&env),
        ),
        (
            client.address.clone(),
            completion_topics,
            (member.clone(), 42u64).into_val(&env),
        ),
    ];
    assert_eq!(env.events().all(), expected);

    client.report_default(&reporter, &member, &99);
    let tier_topics: Vec<Val> = vec![
        &env,
        symbol_short!("rep").into_val(&env),
        symbol_short!("tier").into_val(&env),
    ];
    let default_topics: Vec<Val> = vec![
        &env,
        symbol_short!("rep").into_val(&env),
        symbol_short!("default").into_val(&env),
    ];
    let expected = vec![
        &env,
        (
            client.address.clone(),
            tier_topics,
            (
                member.clone(),
                ReputationTier::Gold,
                ReputationTier::Bronze,
                5_000u32,
            )
                .into_val(&env),
        ),
        (
            client.address.clone(),
            default_topics,
            (member.clone(), 99u64).into_val(&env),
        ),
    ];
    assert_eq!(env.events().all(), expected);
}

#[test]
fn reading_a_record_refreshes_its_long_ttl() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    client.report_completion(&reporter, &member, &1);

    let key = crate::types::DataKey::RepV2(member.clone());
    let initial_ttl = env.as_contract(&client.address, || env.storage().persistent().get_ttl(&key));
    assert!(
        initial_ttl >= ttl_helpers::LONG_TTL_EXTEND,
        "record should start with the long TTL, got {initial_ttl}"
    );
    let original_expiry = initial_ttl;

    env.ledger()
        .with_mut(|l| l.sequence_number = original_expiry - 1);
    let remaining = env.as_contract(&client.address, || env.storage().persistent().get_ttl(&key));
    assert_eq!(remaining, 1);
    assert_eq!(client.get_reputation(&member).completed, 1);

    let refreshed = env.as_contract(&client.address, || env.storage().persistent().get_ttl(&key));
    assert!(
        refreshed >= ttl_helpers::LONG_TTL_EXTEND,
        "read should refresh to the long window, got {refreshed}"
    );

    env.ledger()
        .with_mut(|l| l.sequence_number = original_expiry + 1);
    let r = client.get_reputation(&member);
    assert_eq!(r.completed, 1);
    assert_eq!(r.defaulted, 0);
}

// ---- get_reputations batch view (#70) ------------------------------------

#[test]
fn get_reputations_preserves_order_and_fills_unknowns_with_zero() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    let c = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    client.report_completion(&reporter, &a, &CTX);
    client.report_completion(&reporter, &a, &CTX);
    client.report_default(&reporter, &b, &CTX);

    // c is unknown — must come back as zeroes
    let members = vec![&env, a.clone(), b.clone(), c.clone()];
    let result = client.get_reputations(&members);

    let rep = result.get(0).unwrap();
    assert_eq!((rep.completed, rep.defaulted), (2, 0));
    let rep = result.get(1).unwrap();
    assert_eq!((rep.completed, rep.defaulted), (0, 1));
    let rep = result.get(2).unwrap();
    assert_eq!((rep.completed, rep.defaulted), (0, 0));
}

#[test]
fn get_reputations_empty_vec_returns_empty() {
    let (env, client, _) = setup();
    let members: Vec<Address> = Vec::new(&env);
    assert_eq!(client.get_reputations(&members).len(), 0);
}

#[test]
fn get_reputations_over_cap_returns_batch_too_large() {
    let (env, client, _) = setup();
    let mut members: Vec<Address> = vec![&env];
    for _ in 0..51 {
        members.push_back(Address::generate(&env));
    }
    assert_eq!(
        client.try_get_reputations(&members),
        Err(Ok(Error::BatchTooLarge.into()))
    );
}

// ---- is_reporter view (#71) -----------------------------------------------

#[test]
fn is_reporter_true_after_allow_false_after_revoke() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);

    // Not yet set — defaults to false
    assert!(!client.is_reporter(&reporter));

    client.set_reporter(&admin, &reporter, &true);
    assert!(client.is_reporter(&reporter));

    client.set_reporter(&admin, &reporter, &false);
    assert!(!client.is_reporter(&reporter));
}

// ---- get_admin view (#72) -------------------------------------------------

#[test]
fn get_admin_returns_the_admin_address() {
    let (_, client, admin) = setup();
    assert_eq!(client.get_admin(), admin);
}

#[test]
fn get_admin_panics_before_initialization() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(ReputationContract, ());
    let client = ReputationContractClient::new(&env, &id);
    assert!(client.try_get_admin().is_err());
}

// ---- set_reporter emits event (#73) ---------------------------------------

#[test]
fn set_reporter_emits_reporter_event() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);

    // Each client call is a separate simulated transaction; events().all()
    // returns only the events from the most-recent call.
    client.set_reporter(&admin, &reporter, &true);

    let topics: Vec<Val> = vec![
        &env,
        symbol_short!("rep").into_val(&env),
        symbol_short!("reporter").into_val(&env),
    ];
    let expected = vec![
        &env,
        (
            client.address.clone(),
            topics,
            (reporter.clone(), true).into_val(&env),
        ),
    ];
    assert_eq!(env.events().all(), expected);
}

#[test]
fn set_reporter_revoke_emits_false_event() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);

    client.set_reporter(&admin, &reporter, &true);
    // The second call is a fresh transaction; events() shows only its event.
    client.set_reporter(&admin, &reporter, &false);

    let topics: Vec<Val> = vec![
        &env,
        symbol_short!("rep").into_val(&env),
        symbol_short!("reporter").into_val(&env),
    ];
    let expected = vec![
        &env,
        (
            client.address.clone(),
            topics,
            (reporter.clone(), false).into_val(&env),
        ),
    ];
    assert_eq!(env.events().all(), expected);
}

// ---- Reporter allow-list storage (#75) ------------------------------------

#[test]
fn reporter_flags_live_in_persistent_storage() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    let key = crate::types::DataKey::Reporter(reporter);
    let persistent = env.as_contract(&client.address, || env.storage().persistent().has(&key));
    let instance = env.as_contract(&client.address, || env.storage().instance().has(&key));
    assert!(persistent, "reporter flag must be persistent");
    assert!(!instance, "reporter flag must not stay in instance storage");
}

// ---- Issue #69: version ---------------------------------------------------

#[test]
fn reputation_version_matches_cargo_pkg_version() {
    let (env, client, _) = setup();
    let v = client.version();
    let expected = soroban_sdk::String::from_str(&env, env!("CARGO_PKG_VERSION"));
    assert_eq!(v, expected);
}

// ---- Issue #78: timestamps ------------------------------------------------

#[test]
fn report_completion_records_timestamp() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    env.ledger().with_mut(|l| l.timestamp = 1_000_000);
    client.report_completion(&reporter, &member, &CTX);

    let r = client.get_reputation(&member);
    assert_eq!(r.last_completed_at, Some(1_000_000));
    assert_eq!(r.last_defaulted_at, None);
}

#[test]
fn report_default_records_timestamp() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    env.ledger().with_mut(|l| l.timestamp = 2_000_000);
    client.report_default(&reporter, &member, &CTX);

    let r = client.get_reputation(&member);
    assert_eq!(r.last_defaulted_at, Some(2_000_000));
    assert_eq!(r.last_completed_at, None);
}

#[test]
fn latest_timestamp_overwrites_earlier_one() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    env.ledger().with_mut(|l| l.timestamp = 1_000);
    client.report_completion(&reporter, &member, &CTX);

    env.ledger().with_mut(|l| l.timestamp = 2_000);
    client.report_completion(&reporter, &member, &CTX);

    assert_eq!(
        client.get_reputation(&member).last_completed_at,
        Some(2_000)
    );
}

#[test]
fn v1_record_migrates_on_first_read_with_no_timestamps() {
    let (env, client, _) = setup();
    let member = Address::generate(&env);

    // Write a legacy V1 record directly to storage.
    env.as_contract(&client.address, || {
        env.storage().persistent().set(
            &crate::types::DataKey::Rep(member.clone()),
            &crate::types::ReputationV1 {
                completed: 5,
                defaulted: 2,
            },
        );
    });

    let r = client.get_reputation(&member);
    assert_eq!(r.completed, 5);
    assert_eq!(r.defaulted, 2);
    assert_eq!(r.last_completed_at, None);
    assert_eq!(r.last_defaulted_at, None);

    // After migration the V2 key must exist.
    let has_v2 = env.as_contract(&client.address, || {
        env.storage()
            .persistent()
            .has(&crate::types::DataKey::RepV2(member.clone()))
    });
    assert!(has_v2, "RepV2 key should exist after migration");
}

// ---- Issue #79: admin correction ------------------------------------------

#[test]
fn correct_overwrites_counters() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    client.report_completion(&reporter, &member, &CTX);
    client.report_completion(&reporter, &member, &CTX);
    client.report_default(&reporter, &member, &CTX);

    let reason = Bytes::from_array(&env, &[0xdeu8; 32]);
    client.correct(&member, &5, &0, &reason);

    let r = client.get_reputation(&member);
    assert_eq!(r.completed, 5);
    assert_eq!(r.defaulted, 0);
}

#[test]
fn correct_preserves_timestamps() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    env.ledger().with_mut(|l| l.timestamp = 9_999);
    client.report_completion(&reporter, &member, &CTX);

    let reason = Bytes::from_array(&env, &[0x01u8; 32]);
    client.correct(&member, &10, &1, &reason);

    let r = client.get_reputation(&member);
    assert_eq!(r.completed, 10);
    assert_eq!(r.defaulted, 1);
    assert_eq!(r.last_completed_at, Some(9_999));
}

#[test]
fn correct_without_admin_auth_fails() {
    let (env, client, _) = setup();
    let member = Address::generate(&env);
    let reason = Bytes::from_array(&env, &[0x00u8; 32]);
    env.set_auths(&[]);
    assert!(client.try_correct(&member, &0, &0, &reason).is_err());
}

#[test]
fn correct_requires_admin_auth() {
    let (env, client, admin) = setup();
    let member = Address::generate(&env);
    let reason = Bytes::from_array(&env, &[0xabu8; 32]);
    client.correct(&member, &3, &1, &reason);
    assert_eq!(
        env.auths(),
        expected_auth(
            &client,
            &admin,
            "correct",
            (member.clone(), 3u32, 1u32, reason.clone()).into_val(&env),
        )
    );
}

// ---- Issue #80: score -----------------------------------------------------

#[test]
fn score_zero_for_unknown_member() {
    let (env, client, _) = setup();
    let stranger = Address::generate(&env);
    assert_eq!(client.score(&stranger), 0);
}

#[test]
fn score_perfect_with_no_defaults() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    client.report_completion(&reporter, &member, &CTX);
    client.report_completion(&reporter, &member, &CTX);
    assert_eq!(client.score(&member), 10_000);
}

#[test]
fn score_zero_with_no_completions() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    client.report_default(&reporter, &member, &CTX);
    assert_eq!(client.score(&member), 0);
}

#[test]
fn score_mixed_record() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    // 3 completions, 1 default → 3/4 × 10 000 = 7 500
    client.report_completion(&reporter, &member, &CTX);
    client.report_completion(&reporter, &member, &CTX);
    client.report_completion(&reporter, &member, &CTX);
    client.report_default(&reporter, &member, &CTX);
    assert_eq!(client.score(&member), 7_500);
}

// ---- Issue #81: contract address check ------------------------------------

#[test]
fn account_address_rejected_as_reporter() {
    let (env, client, admin) = setup();
    // register_stellar_asset_contract_v2 creates a real Stellar account entry
    // in the test ledger, so executable() returns Some(Executable::Account).
    let sac = env.register_stellar_asset_contract_v2(Address::generate(&env));
    let account_addr = sac.issuer().address();
    assert_eq!(
        client.try_set_reporter(&admin, &account_addr, &true),
        Err(Ok(Error::NotContractAddress.into()))
    );
}

#[test]
fn unregistered_contract_address_accepted_as_reporter() {
    // Address::generate creates an unregistered contract address.
    // executable() returns None for it, which is not Some(Account), so it
    // passes the check — an admin may whitelist a contract before it deploys.
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    assert!(client.try_set_reporter(&admin, &reporter, &true).is_ok());
}

// ---- get_score: 0–100 normalized completion ratio (#263) ------------------

#[test]
fn get_score_is_zero_without_history() {
    let (env, client, _) = setup();
    let stranger = Address::generate(&env);
    assert_eq!(client.get_score(&stranger), 0);
}

#[test]
fn get_score_scales_completion_ratio_to_0_100() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    // All completions -> 100.
    let perfect = Address::generate(&env);
    client.report_completion(&reporter, &perfect, &CTX);
    client.report_completion(&reporter, &perfect, &CTX);
    assert_eq!(client.get_score(&perfect), 100);

    // 3 completed, 1 defaulted -> 75.
    let mixed = Address::generate(&env);
    client.report_completion(&reporter, &mixed, &CTX);
    client.report_completion(&reporter, &mixed, &CTX);
    client.report_completion(&reporter, &mixed, &CTX);
    client.report_default(&reporter, &mixed, &CTX);
    assert_eq!(client.get_score(&mixed), 75);

    // All defaults -> 0.
    let bad = Address::generate(&env);
    client.report_default(&reporter, &bad, &CTX);
    assert_eq!(client.get_score(&bad), 0);
}

// ---- Configurable record TTL (#262) ---------------------------------------

#[test]
fn record_ttl_defaults_to_the_long_window() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    // No TTL configured: get_record_ttl is None and records use the long TTL.
    assert_eq!(client.get_record_ttl(), None);
    client.report_completion(&reporter, &member, &CTX);
    let key = crate::types::DataKey::RepV2(member.clone());
    let ttl = env.as_contract(&client.address, || env.storage().persistent().get_ttl(&key));
    assert!(
        ttl >= ttl_helpers::LONG_TTL_EXTEND,
        "default record TTL should be the long window, got {ttl}"
    );
}

#[test]
fn configured_short_ttl_is_applied_and_record_expires() {
    let (env, client, admin) = setup();
    // A low storage floor so the short configured TTL actually governs.
    env.ledger().with_mut(|l| {
        l.min_persistent_entry_ttl = 1;
        l.max_entry_ttl = 3_110_400;
    });
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    let short: u32 = 100_000;
    client.set_record_ttl(&short);
    assert_eq!(client.get_record_ttl(), Some(short));

    let s0 = env.ledger().sequence();
    client.report_completion(&reporter, &member, &CTX);
    let key = crate::types::DataKey::RepV2(member.clone());
    let ttl = env.as_contract(&client.address, || env.storage().persistent().get_ttl(&key));
    assert_eq!(ttl, short, "record should use the configured short TTL");
    assert!(
        ttl < ttl_helpers::LONG_TTL_EXTEND,
        "configured TTL should be far shorter than the default long window"
    );

    // The record now lives only `short` ledgers: one ledger before its expiry
    // its remaining TTL has wound down to 1, so it will be archived on-network
    // shortly after (the default long window would still have ~3M ledgers left).
    env.ledger()
        .with_mut(|l| l.sequence_number = s0 + short - 1);
    let remaining = env.as_contract(&client.address, || env.storage().persistent().get_ttl(&key));
    assert_eq!(remaining, 1, "record is one ledger from expiry");
}

#[test]
fn set_record_ttl_requires_admin_auth() {
    let (env, client, admin) = setup();
    client.set_record_ttl(&500_000);
    // The authorized invocation is attributed to the admin.
    let auths = env.auths();
    assert_eq!(auths.len(), 1);
    assert_eq!(auths[0].0, admin);
}

// ── #225 batch reporting ─────────────────────────────────────────────────────

#[test]
fn batch_report_completion_records_every_member() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    let c = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    client.batch_report_completion(
        &reporter,
        &vec![&env, a.clone(), b.clone(), c.clone()],
        &CTX,
    );

    for m in [&a, &b, &c] {
        let r = client.get_reputation(m);
        assert_eq!(r.completed, 1, "each member gets one completion");
        assert_eq!(r.defaulted, 0);
        assert_eq!(r.last_completed_at, Some(env.ledger().timestamp()));
    }
}

#[test]
fn batch_report_default_records_every_member() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    client.batch_report_default(&reporter, &vec![&env, a.clone(), b.clone()], &CTX);

    for m in [&a, &b] {
        let r = client.get_reputation(m);
        assert_eq!(r.defaulted, 1);
        assert_eq!(r.completed, 0);
        assert_eq!(r.last_defaulted_at, Some(env.ledger().timestamp()));
    }
}

#[test]
fn batch_matches_a_sequence_of_single_calls() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let batched = Address::generate(&env);
    let singly = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    client.batch_report_completion(
        &reporter,
        &vec![&env, batched.clone(), batched.clone()],
        &CTX,
    );
    client.report_completion(&reporter, &singly, &CTX);
    client.report_completion(&reporter, &singly, &CTX);

    // A repeated address counts once per occurrence, exactly as the single
    // entry point would, and the single entry points still work (#225 keeps
    // them for backward compatibility).
    assert_eq!(
        client.get_reputation(&batched),
        client.get_reputation(&singly)
    );
    assert_eq!(client.get_reputation(&batched).completed, 2);
}

#[test]
fn empty_batch_records_nothing() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    client.batch_report_completion(&reporter, &Vec::<Address>::new(&env), &CTX);
    client.batch_report_default(&reporter, &Vec::<Address>::new(&env), &CTX);

    // Each client call is its own simulated transaction, so the buffer holds
    // only the last one: an empty batch emits nothing at all.
    let no_events: Vec<(Address, Vec<Val>, Val)> = vec![&env];
    assert_eq!(env.events().all(), no_events);
}

#[test]
fn batch_emits_one_event_per_member() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    client.batch_report_completion(&reporter, &vec![&env, a.clone(), b.clone()], &CTX);

    // The buffer holds only this invocation's events. Each member's single
    // completion takes their score to 100% (Bronze -> Gold, #353), so a `tier`
    // event precedes each `complete` event, exactly as a single `report_completion`
    // would emit them.
    let tier = |m: &Address| {
        (
            client.address.clone(),
            (symbol_short!("rep"), symbol_short!("tier")).into_val(&env),
            (
                m.clone(),
                ReputationTier::Bronze,
                ReputationTier::Gold,
                10_000u32,
            )
                .into_val(&env),
        )
    };
    let complete = |m: &Address| {
        (
            client.address.clone(),
            (symbol_short!("rep"), symbol_short!("complete")).into_val(&env),
            (m.clone(), CTX).into_val(&env),
        )
    };
    let expected = vec![&env, tier(&a), complete(&a), tier(&b), complete(&b)];
    assert_eq!(env.events().all(), expected);
}

#[test]
#[should_panic(expected = "Error(Contract, #4)")]
fn batch_report_completion_rejects_unlisted_reporter() {
    let (env, client, _) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.batch_report_completion(&reporter, &vec![&env, member], &CTX);
}

#[test]
#[should_panic(expected = "Error(Contract, #4)")]
fn batch_report_default_rejects_unlisted_reporter() {
    let (env, client, _) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.batch_report_default(&reporter, &vec![&env, member], &CTX);
}

#[test]
fn batch_report_requires_reporter_auth() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    client.batch_report_completion(&reporter, &vec![&env, member.clone()], &CTX);

    let auths = env.auths();
    assert_eq!(auths[0].0, reporter);
    assert_eq!(
        auths[0].1.function,
        AuthorizedFunction::Contract((
            client.address.clone(),
            Symbol::new(&env, "batch_report_completion"),
            (reporter.clone(), vec![&env, member.clone()], CTX,).into_val(&env),
        ))
    );
}

// ── #226 outcome history ─────────────────────────────────────────────────────

#[test]
fn history_returns_a_single_page_in_insertion_order() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    client.report_completion(&reporter, &member, &1);
    env.ledger().with_mut(|l| l.timestamp += 60);
    client.report_default(&reporter, &member, &2);
    env.ledger().with_mut(|l| l.timestamp += 60);
    client.report_completion(&reporter, &member, &3);
    let last = env.ledger().timestamp();

    assert_eq!(client.get_history_len(&member), 3);
    let history = client.get_history(&member, &0, &100);
    assert_eq!(history.len(), 3);
    assert_eq!(
        history.get_unchecked(0),
        ReputationRecord {
            outcome: Outcome::Completed,
            context: 1,
            at: last - 120
        }
    );
    assert_eq!(
        history.get_unchecked(1),
        ReputationRecord {
            outcome: Outcome::Defaulted,
            context: 2,
            at: last - 60
        }
    );
    assert_eq!(
        history.get_unchecked(2),
        ReputationRecord {
            outcome: Outcome::Completed,
            context: 3,
            at: last
        }
    );
}

#[test]
fn history_pages_with_offset_and_limit() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    for context in 0..5u64 {
        client.report_completion(&reporter, &member, &context);
    }

    let first = client.get_history(&member, &0, &2);
    assert_eq!(first.len(), 2);
    assert_eq!(first.get_unchecked(0).context, 0);
    assert_eq!(first.get_unchecked(1).context, 1);

    let second = client.get_history(&member, &2, &2);
    assert_eq!(second.len(), 2);
    assert_eq!(second.get_unchecked(0).context, 2);
    assert_eq!(second.get_unchecked(1).context, 3);

    // Last page is short, and paging past the end is empty rather than an error.
    let third = client.get_history(&member, &4, &2);
    assert_eq!(third.len(), 1);
    assert_eq!(third.get_unchecked(0).context, 4);
    assert_eq!(client.get_history(&member, &5, &2).len(), 0);
    assert_eq!(client.get_history(&member, &99, &2).len(), 0);
    // A limit of 0 returns nothing.
    assert_eq!(client.get_history(&member, &0, &0).len(), 0);
}

#[test]
fn history_page_size_is_capped_at_100() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    for context in 0..105u64 {
        client.report_completion(&reporter, &member, &context);
    }
    assert_eq!(client.get_history_len(&member), 105);

    // An over-sized limit is clamped, not rejected.
    let page = client.get_history(&member, &0, &u32::MAX);
    assert_eq!(page.len(), crate::MAX_HISTORY_PAGE);
    assert_eq!(page.get_unchecked(0).context, 0);
    assert_eq!(page.get_unchecked(99).context, 99);

    let rest = client.get_history(&member, &100, &100);
    assert_eq!(rest.len(), 5);
    assert_eq!(rest.get_unchecked(0).context, 100);
}

#[test]
fn history_of_unknown_member_is_empty() {
    let (env, client, _) = setup();
    let stranger = Address::generate(&env);
    assert_eq!(client.get_history_len(&stranger), 0);
    assert_eq!(client.get_history(&stranger, &0, &100).len(), 0);
}

#[test]
fn batch_reports_append_history_for_every_member() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);

    client.batch_report_completion(&reporter, &vec![&env, a.clone(), b.clone()], &CTX);
    client.batch_report_default(&reporter, &vec![&env, a.clone()], &CTX);

    assert_eq!(client.get_history_len(&a), 2);
    assert_eq!(client.get_history_len(&b), 1);
    let ha = client.get_history(&a, &0, &100);
    assert_eq!(ha.get_unchecked(0).outcome, Outcome::Completed);
    assert_eq!(ha.get_unchecked(1).outcome, Outcome::Defaulted);
    assert_eq!(
        client.get_history(&b, &0, &100).get_unchecked(0).outcome,
        Outcome::Completed
    );
}

#[test]
fn reading_history_refreshes_each_record_ttl() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    client.report_completion(&reporter, &member, &1);
    client.report_default(&reporter, &member, &2);

    let keys = [
        crate::types::DataKey::HistRec(member.clone(), 0),
        crate::types::DataKey::HistRec(member.clone(), 1),
        crate::types::DataKey::HistLen(member.clone()),
    ];
    let initial = env.as_contract(&client.address, || {
        env.storage().persistent().get_ttl(&keys[0])
    });
    assert!(
        initial >= ttl_helpers::LONG_TTL_EXTEND,
        "records should start with the long TTL, got {initial}"
    );

    // Let every entry run down to its last ledger, then read the history.
    env.ledger().with_mut(|l| l.sequence_number = initial - 1);
    for key in &keys {
        let remaining =
            env.as_contract(&client.address, || env.storage().persistent().get_ttl(key));
        assert_eq!(remaining, 1, "entry should be one ledger from expiry");
    }
    assert_eq!(client.get_history(&member, &0, &100).len(), 2);

    for key in &keys {
        let refreshed =
            env.as_contract(&client.address, || env.storage().persistent().get_ttl(key));
        assert!(
            refreshed >= ttl_helpers::LONG_TTL_EXTEND,
            "reading history should refresh the entry, got {refreshed}"
        );
    }
}

#[test]
fn correct_leaves_history_untouched() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    client.report_default(&reporter, &member, &CTX);

    client.correct(&member, &1, &0, &Bytes::from_array(&env, &[9u8; 4]));

    // Counters are corrected; the record of what was actually reported stays.
    assert_eq!(client.get_reputation(&member).completed, 1);
    assert_eq!(client.get_reputation(&member).defaulted, 0);
    assert_eq!(client.get_history_len(&member), 1);
    assert_eq!(
        client
            .get_history(&member, &0, &100)
            .get_unchecked(0)
            .outcome,
        Outcome::Defaulted
    );
}

#[test]
fn decay_weights_new_reports_and_corrections_reset_history() {
    let (env, rep, admin) = setup();
    let member = Address::generate(&env);
    let reporter = Address::generate(&env);
    rep.set_reporter(&admin, &reporter, &true);
    rep.report_default(&reporter, &member, &1);
    assert_eq!(rep.decay(), 10_000);
    rep.set_decay(&5_000);
    rep.report_completion(&reporter, &member, &2);
    assert_eq!(rep.score(&member), 6666);
    rep.report_default(&reporter, &member, &3);
    assert_eq!(rep.get_score(&member), 28);
    rep.correct(&member, &3, &1, &Bytes::new(&env));
    assert_eq!(rep.score(&member), 7500);
    assert!(rep.try_set_decay(&10_001).is_err());
}

#[test]
fn stake_is_locked_slashed_and_returned_to_member() {
    let (env, rep, admin) = setup();
    let member = Address::generate(&env);
    let reporter = Address::generate(&env);
    let treasury = Address::generate(&env);
    rep.set_reporter(&admin, &reporter, &true);
    let asset = env
        .register_stellar_asset_contract_v2(admin.clone())
        .address();
    let token = soroban_sdk::token::Client::new(&env, &asset);
    soroban_sdk::token::StellarAssetClient::new(&env, &asset).mint(&member, &200);
    assert!(rep.try_stake(&member, &100).is_err());
    rep.configure_staking(&asset, &treasury, &10);
    assert!(rep.try_configure_staking(&asset, &treasury, &10).is_err());
    assert!(rep.try_stake(&member, &0).is_err());
    rep.stake(&member, &100);
    assert_eq!(token.balance(&member), 100);
    assert_eq!(token.balance(&rep.address), 100);
    assert_eq!(rep.get_score(&member), 10);
    assert!(rep.try_unstake(&member, &1).is_err());
    rep.report_default(&reporter, &member, &1);
    assert_eq!(token.balance(&treasury), 10);
    assert_eq!(token.balance(&rep.address), 90);
    let (_, amount, unlock) = rep.reputation_view(&member);
    assert_eq!(amount, 90);
    assert_eq!(rep.get_score(&member), 9);
    env.ledger().set_timestamp(unlock);
    assert!(rep.try_unstake(&member, &91).is_err());
    rep.unstake(&member, &90);
    assert_eq!(token.balance(&member), 190);
    assert_eq!(token.balance(&rep.address), 0);
    assert_eq!(rep.reputation_view(&member).1, 0);
    assert_eq!(rep.get_score(&member), 0);
}

// ---- #31: admin-gated upgrade ---------------------------------------------

mod v2 {
    use crate::types::{DataKey, Reputation};
    use soroban_sdk::{contract, contractimpl, Address, Env, String};

    #[contract]
    pub struct ReputationV2;

    #[contractimpl]
    impl ReputationV2 {
        pub fn version(env: Env) -> String {
            String::from_str(&env, "reputation-v2")
        }

        pub fn get_reputation(env: Env, member: Address) -> Reputation {
            env.storage()
                .persistent()
                .get(&DataKey::RepV2(member))
                .unwrap_or(Reputation {
                    completed: 0,
                    defaulted: 0,
                    last_completed_at: None,
                    last_defaulted_at: None,
                })
        }
    }
}

#[test]
fn upgrade_emits_event_and_keeps_records() {
    let (env, client, admin) = setup();
    let reporter = Address::generate(&env);
    let member = Address::generate(&env);
    client.set_reporter(&admin, &reporter, &true);
    client.report_completion(&reporter, &member, &CTX);
    let before = client.get_reputation(&member);

    let new_wasm_hash = env.upload(v2::ReputationV2);
    client.upgrade(&admin, &new_wasm_hash);

    let topics: Vec<Val> = vec![
        &env,
        symbol_short!("rep").into_val(&env),
        Symbol::new(&env, "upgrade").into_val(&env),
    ];
    let expected = vec![
        &env,
        (
            client.address.clone(),
            topics,
            new_wasm_hash.clone().into_val(&env),
        ),
    ];
    assert_eq!(
        env.events().all().filter_by_contract(&client.address),
        expected
    );

    // Calls now dispatch to the second Wasm, and the stored record survived.
    let upgraded = v2::ReputationV2Client::new(&env, &client.address);
    assert_eq!(upgraded.version(), String::from_str(&env, "reputation-v2"));
    assert_eq!(upgraded.get_reputation(&member), before);
}

#[test]
#[should_panic]
fn non_admin_upgrade_panics() {
    let (env, client, _) = setup();
    let impostor = Address::generate(&env);
    let new_wasm_hash = env.upload(v2::ReputationV2);

    // mock_all_auths satisfies require_auth; the stored-admin check must reject.
    client.upgrade(&impostor, &new_wasm_hash);
}

#[test]
fn upgrade_without_admin_auth_fails() {
    let (env, client, admin) = setup();
    let new_wasm_hash = env.upload(v2::ReputationV2);
    env.set_auths(&[]);

    assert!(client.try_upgrade(&admin, &new_wasm_hash).is_err());
}

// ---- #33: two-step admin transfer -----------------------------------------

#[test]
fn propose_and_accept_admin_transfers_control() {
    let (env, client, admin) = setup();
    let new_admin = Address::generate(&env);

    client.propose_admin(&admin, &new_admin);

    let topics: Vec<Val> = vec![
        &env,
        symbol_short!("rep").into_val(&env),
        Symbol::new(&env, "propose_admin").into_val(&env),
    ];
    let expected = vec![
        &env,
        (
            client.address.clone(),
            topics,
            new_admin.clone().into_val(&env),
        ),
    ];
    assert_eq!(
        env.events().all().filter_by_contract(&client.address),
        expected
    );

    // The old admin is still in control until acceptance.
    assert_eq!(client.get_admin(), admin);

    client.accept_admin(&new_admin);

    let topics: Vec<Val> = vec![
        &env,
        symbol_short!("rep").into_val(&env),
        Symbol::new(&env, "accept_admin").into_val(&env),
    ];
    let expected = vec![
        &env,
        (
            client.address.clone(),
            topics,
            new_admin.clone().into_val(&env),
        ),
    ];
    assert_eq!(
        env.events().all().filter_by_contract(&client.address),
        expected
    );
    assert_eq!(client.get_admin(), new_admin);

    // The old admin no longer passes the stored-admin check.
    assert_eq!(
        client.try_propose_admin(&admin, &admin),
        Err(Ok(Error::NotAdmin.into()))
    );
}

#[test]
#[should_panic]
fn non_admin_propose_panics() {
    let (env, client, _) = setup();
    let impostor = Address::generate(&env);
    let new_admin = Address::generate(&env);

    client.propose_admin(&impostor, &new_admin);
}

#[test]
fn accept_without_proposal_fails_not_pending() {
    let (env, client, _) = setup();
    let stranger = Address::generate(&env);

    assert_eq!(
        client.try_accept_admin(&stranger),
        Err(Ok(Error::NotPendingAdmin.into()))
    );
}

#[test]
fn only_proposed_address_can_accept() {
    let (env, client, admin) = setup();
    let proposed = Address::generate(&env);
    let other = Address::generate(&env);

    client.propose_admin(&admin, &proposed);
    assert_eq!(
        client.try_accept_admin(&other),
        Err(Ok(Error::NotPendingAdmin.into()))
    );
    assert_eq!(client.get_admin(), admin);

    client.accept_admin(&proposed);
    assert_eq!(client.get_admin(), proposed);
}

#[test]
fn accept_without_auth_fails() {
    let (env, client, admin) = setup();
    let proposed = Address::generate(&env);
    client.propose_admin(&admin, &proposed);
    env.set_auths(&[]);

    assert!(client.try_accept_admin(&proposed).is_err());
}
