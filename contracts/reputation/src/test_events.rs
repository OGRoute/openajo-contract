//! Pins the wire format (topics and data) of every `reputation` event (#12).
//! The app repo's indexer decodes these, so a failure here is a breaking change.
#![cfg(test)]

extern crate std;

use crate::{
    events,
    types::{Reputation, ReputationTier},
    ReputationContract,
};
use soroban_sdk::{
    symbol_short,
    testutils::{Address as _, Events as _},
    vec, Address, Bytes, Env, IntoVal, Symbol, Val,
};

/// Emits inside the contract's context and asserts the single event published
/// is `(("rep", action), data)`.
fn check<D: IntoVal<Env, Val>>(
    env: &Env,
    id: &Address,
    action: &str,
    data: D,
    emit: impl FnOnce(),
) {
    env.as_contract(id, emit);
    let topics: soroban_sdk::Vec<Val> = vec![
        env,
        symbol_short!("rep").into_val(env),
        Symbol::new(env, action).into_val(env),
    ];
    let expected = vec![env, (id.clone(), topics, data.into_val(env))];
    assert_eq!(env.events().all(), expected, "event `{action}`");
}

#[test]
fn every_reputation_event_keeps_its_topics_and_data() {
    let env = Env::default();
    let e = &env;
    // `ReputationContract` has no constructor arguments.
    let id = env.register(ReputationContract, ());
    let a = Address::generate(e);
    let before = Reputation {
        completed: 1,
        defaulted: 2,
        last_completed_at: Some(10),
        last_defaulted_at: None,
    };
    let after = Reputation {
        defaulted: 1,
        ..before.clone()
    };
    let reason = Bytes::from_array(e, &[1, 2, 3]);

    check(e, &id, "init", a.clone(), || events::init(e, &a));
    check(e, &id, "reporter", (a.clone(), true), || {
        events::reporter_set(e, &a, true)
    });
    check(e, &id, "recordttl", 99u32, || events::record_ttl_set(e, 99));
    check(e, &id, "complete", (a.clone(), 7u64), || {
        events::completion(e, &a, 7)
    });
    check(e, &id, "default", (a.clone(), 7u64), || {
        events::defaulted(e, &a, 7)
    });
    check(
        e,
        &id,
        "correct",
        (a.clone(), before.clone(), after.clone(), reason.clone()),
        || events::correction(e, &a, &before, &after, &reason),
    );
    check(
        e,
        &id,
        "tier",
        (
            a.clone(),
            ReputationTier::Bronze,
            ReputationTier::Silver,
            7_000u32,
        ),
        || {
            events::tier_changed(
                e,
                &a,
                &ReputationTier::Bronze,
                &ReputationTier::Silver,
                7_000,
            )
        },
    );
    check(e, &id, "tiers", (7_000u32, 9_000u32), || {
        events::tier_thresholds_set(e, 7_000, 9_000)
    });
}
