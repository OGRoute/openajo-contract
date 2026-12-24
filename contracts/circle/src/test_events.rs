//! Pins the wire format (topics and data) of every `circle` event (#12).
//! The app repo's indexer decodes these, so a failure here is a breaking change.
#![cfg(test)]

extern crate std;

use crate::{events, CircleContract};
use soroban_sdk::{
    symbol_short,
    testutils::{Address as _, Events as _},
    vec, Address, Env, IntoVal, Symbol, Val,
};

/// Emits inside the contract's context and asserts the single event published
/// is `(("circle", action), data)`.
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
        symbol_short!("circle").into_val(env),
        Symbol::new(env, action).into_val(env),
    ];
    let expected = vec![env, (id.clone(), topics, data.into_val(env))];
    assert_eq!(env.events().all(), expected, "event `{action}`");
}

#[test]
fn every_circle_event_keeps_its_topics_and_data() {
    let env = Env::default();
    env.mock_all_auths();
    let e = &env;
    let id = env.register(CircleContract, (Address::generate(e), Address::generate(e)));
    let a = Address::generate(e);
    let b = Address::generate(e);
    let who = vec![e, a.clone(), b.clone()];

    check(e, &id, "init", (a.clone(), b.clone()), || {
        events::init(e, &a, &b)
    });
    check(e, &id, "create", (7u32, a.clone()), || {
        events::create(e, 7, &a)
    });
    check(e, &id, "join", (7u32, a.clone()), || events::join(e, 7, &a));
    check(e, &id, "leave", (7u32, a.clone()), || {
        events::leave(e, 7, &a)
    });
    check(e, &id, "remove", (7u32, a.clone()), || {
        events::remove(e, 7, &a)
    });
    check(e, &id, "start", 7u32, || events::start(e, 7));
    check(
        e,
        &id,
        "metrics",
        (a.clone(), 2u32, 9u32, 40u64, 1_500i128),
        || events::metrics(e, &a, 2, 9, 40, 1_500),
    );
    check(e, &id, "paused", true, || events::paused(e, true));
    check(e, &id, "expire", 7u32, || events::expire(e, 7));
    check(e, &id, "creator", (7u32, a.clone(), b.clone()), || {
        events::creator_transferred(e, 7, &a, &b)
    });
    check(e, &id, "contrib", (7u32, a.clone(), 2u32), || {
        events::contrib(e, 7, &a, 2)
    });
    check(e, &id, "bonus", (7u32, a.clone(), 10i128, 2u32), || {
        events::early_bonus(e, 7, &a, 10, 2)
    });
    check(e, &id, "invite", (7u32, a.clone(), b.clone()), || {
        events::invite(e, 7, &a, &b)
    });
    check(
        e,
        &id,
        "contrib_for",
        (7u32, a.clone(), b.clone(), 2u32),
        || events::contrib_for(e, 7, &a, &b, 2),
    );
    check(
        e,
        &id,
        "received",
        (7u32, a.clone(), b.clone(), a.clone(), 100i128),
        || events::received(e, 7, &a, &b, &a, 100),
    );
    let r = soroban_sdk::BytesN::from_array(e, &[9u8; 32]);
    check(e, &id, "anchor_set", (a.clone(), true), || {
        events::anchor_set(e, &a, true)
    });
    check(
        e,
        &id,
        "anchor_open",
        (7u32, a.clone(), b.clone(), r.clone(), 1_700_000_600u64),
        || events::anchor_open(e, 7, &a, &b, &r, 1_700_000_600),
    );
    check(
        e,
        &id,
        "anchor_conf",
        (7u32, a.clone(), b.clone(), r.clone(), 100i128),
        || events::anchor_confirmed(e, 7, &a, &b, &r, 100),
    );
    check(
        e,
        &id,
        "anchor_exp",
        (7u32, a.clone(), b.clone(), r.clone()),
        || events::anchor_expired(e, 7, &a, &b, &r),
    );
    check(e, &id, "prepaid", (7u32, a.clone(), 3u32, 300i128), || {
        events::prepaid(e, 7, &a, 3, 300)
    });
    check(
        e,
        &id,
        "prepaid_refunded",
        (7u32, a.clone(), 200i128),
        || events::prepaid_refunded(e, 7, &a, 200),
    );
    check(e, &id, "refund", (7u32, a.clone(), 150i128), || {
        events::refund(e, 7, &a, 150)
    });
    check(e, &id, "slash", (7u32, a.clone(), 100i128), || {
        events::slash(e, 7, &a, 100)
    });
    check(e, &id, "default", (7u32, a.clone()), || {
        events::defaulted(e, 7, &a)
    });
    check(e, &id, "exited", (7u32, a.clone(), 50i128), || {
        events::exited(e, 7, &a, 50)
    });
    check(
        e,
        &id,
        "payout",
        (7u32, a.clone(), 300i128, 2u32, 3i128),
        || events::payout(e, 7, &a, 300, 2, 3),
    );
    check(e, &id, "swappos", (7u32, a.clone(), b.clone()), || {
        events::swap_pos(e, 7, &a, &b)
    });
    check(e, &id, "complete", 7u32, || events::complete(e, 7));
    check(e, &id, "cancel", 7u32, || events::cancel(e, 7));
    check(
        e,
        &id,
        "settle",
        (7u32, 2u32, who.clone(), 100i128, Some(a.clone())),
        || events::settle(e, 7, 2, &who, 100, Some(a.clone())),
    );
    check(
        e,
        &id,
        "settle",
        (7u32, 2u32, who.clone(), 100i128, None::<Address>),
        || events::settle(e, 7, 2, &who, 100, None),
    );
    check(e, &id, "keeperrew", (7u32, a.clone(), 5i128), || {
        events::keeper_reward(e, 7, &a, 5)
    });
    check(e, &id, "orderset", 7u32, || events::order_set(e, 7));
    check(e, &id, "tokallow", (a.clone(), true), || {
        events::token_allowed(e, &a, true)
    });
    check(e, &id, "allowset", false, || {
        events::allowlist_set(e, false)
    });
    check(
        e,
        &id,
        "fee_updated",
        (10i128, a.clone(), b.clone()),
        || events::fee_updated(e, 10, &a, &b),
    );
    check(
        e,
        &id,
        "circle_cancelled_partial",
        (7u32, 1u32, 2u32),
        || events::cancel_partial(e, 7, 1, 2),
    );
    check(
        e,
        &id,
        "cycle_skipped",
        (7u32, 2u32, 100i128, Some(a.clone())),
        || events::cycle_skipped(e, 7, 2, 100, &Some(a.clone())),
    );
    check(e, &id, "feewdraw", (a.clone(), 42i128), || {
        events::fees_withdrawn(e, &a, 42)
    });
    check(e, &id, "recurred", (7u32, 8u32), || {
        events::recurred(e, 7, 8)
    });
    check(e, &id, "renewal_optout", (7u32, a.clone()), || {
        events::renewal_opt_out(e, 7, &a)
    });
}
