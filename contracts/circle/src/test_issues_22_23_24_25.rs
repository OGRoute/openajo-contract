//! `cycle_deadline` outside `Active` (#22), TTL of circle entries across long
//! cycles (#23), instance TTL on every state-changing call (#24) and the
//! `leave` event (#25).
#![cfg(test)]

extern crate std;

use crate::{
    storage::DataKey,
    test_utils::{params, setup, Fixture},
    types::{CircleParams, CircleStatus},
    CircleContract, CircleContractClient,
};
use soroban_sdk::{
    symbol_short,
    testutils::{
        storage::{Instance as _, Persistent as _},
        Address as _, Events as _, Ledger,
    },
    token::{StellarAssetClient, TokenClient},
    vec, Address, Bytes, BytesN, Env, IntoVal, Symbol, Val,
};
use ttl_helpers::TTL_EXTEND;

const DAY: u64 = 24 * 60 * 60;
const LEDGER_SECS: u64 = 5;
/// A cycle far longer than the ~30 days a plain write keeps an entry alive.
const LONG_PERIOD: u64 = 60 * DAY;
const LONG_PERIOD_LEDGERS: u32 = (LONG_PERIOD / LEDGER_SECS) as u32;

fn create(f: &Fixture, change: impl FnOnce(&mut CircleParams)) -> u32 {
    let mut p = params(&f.env, &f.token.address, 3);
    change(&mut p);
    f.client.create_circle_with_params(&f.members[0], &p)
}

fn fill(f: &Fixture, id: u32) {
    let [_, b, c] = &f.members;
    f.client.join(&id, b);
    f.client.join(&id, c);
}

// ---- #22 ------------------------------------------------------------------

#[test]
fn cycle_deadline_is_zero_while_open() {
    let f = setup();
    let id = create(&f, |_| {});
    f.client.join(&id, &f.members[1]);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Open);
    assert_eq!(f.client.cycle_deadline(&id), 0);
}

#[test]
fn cycle_deadline_is_start_plus_period_once_active() {
    let f = setup();
    f.env.ledger().with_mut(|l| l.timestamp = 1_000);
    let id = create(&f, |_| {});
    fill(&f, id);
    assert_eq!(f.client.cycle_deadline(&id), 1_000 + 3600);
}

#[test]
fn cycle_deadline_is_zero_once_cancelled() {
    let f = setup();
    let id = create(&f, |_| {});
    f.client.cancel(&id, &f.members[0]);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Cancelled);
    assert_eq!(f.client.cycle_deadline(&id), 0);
}

#[test]
fn cycle_deadline_is_zero_once_completed() {
    let f = setup();
    let id = create(&f, |_| {});
    fill(&f, id);
    for _ in 0..3 {
        for m in f.members.iter() {
            f.client.contribute(&id, m);
        }
        f.client.settle_cycle(&id, &f.members[0]);
    }
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);
    assert_eq!(f.client.cycle_deadline(&id), 0);
}

// ---- #23 ------------------------------------------------------------------

/// The smallest TTL across the circle, member list and every member entry.
fn min_entry_ttl(f: &Fixture, id: u32) -> u32 {
    f.env.as_contract(&f.client.address, || {
        let storage = f.env.storage().persistent();
        f.members
            .iter()
            .map(|m| storage.get_ttl(&DataKey::Member(id, m.clone())))
            .chain([
                storage.get_ttl(&DataKey::Circle(id)),
                storage.get_ttl(&DataKey::Members(id)),
            ])
            .min()
            .unwrap()
    })
}

fn advance_ledgers(env: &Env, ledgers: u32) {
    env.ledger().with_mut(|l| {
        l.sequence_number += ledgers;
        l.timestamp += u64::from(ledgers) * LEDGER_SECS;
    });
}

#[test]
fn activation_keeps_every_entry_alive_for_a_whole_long_cycle() {
    let f = setup();
    let id = create(&f, |p| p.period_secs = LONG_PERIOD);
    fill(&f, id);
    assert!(min_entry_ttl(&f, id) >= LONG_PERIOD_LEDGERS);

    // Right up to the deadline, with nobody calling anything, the entries
    // (and the instance) are still there.
    advance_ledgers(&f.env, LONG_PERIOD_LEDGERS);
    assert!(min_entry_ttl(&f, id) > 0);
    assert_eq!(
        f.client.get_circle(&id).status,
        CircleStatus::Active,
        "readable without a restore"
    );
}

#[test]
fn contribute_tops_up_the_entries_it_touches_near_expiry() {
    let f = setup();
    let id = create(&f, |p| p.period_secs = LONG_PERIOD);
    fill(&f, id);
    let ttl = |f: &Fixture, key: DataKey| {
        f.env.as_contract(&f.client.address, || {
            f.env.storage().persistent().get_ttl(&key)
        })
    };
    let a = f.members[0].clone();

    // With a full cycle still in hand, nothing is extended.
    let before = ttl(&f, DataKey::Circle(id));
    advance_ledgers(&f.env, 1_000);
    f.client.contribute(&id, &a);
    assert_eq!(ttl(&f, DataKey::Circle(id)), before - 1_000);

    // Once less than a cycle remains, the next contribution restores it.
    let b = f.members[1].clone();
    advance_ledgers(&f.env, TTL_EXTEND);
    f.env
        .ledger()
        .with_mut(|l| l.timestamp -= u64::from(TTL_EXTEND) * LEDGER_SECS);
    f.client.contribute(&id, &b);
    for key in [
        DataKey::Circle(id),
        DataKey::Members(id),
        DataKey::Member(id, b.clone()),
    ] {
        assert!(ttl(&f, key) >= LONG_PERIOD_LEDGERS);
    }
}

#[test]
fn settlement_keeps_every_entry_alive_for_the_next_long_cycle() {
    let f = setup();
    let id = create(&f, |p| p.period_secs = LONG_PERIOD);
    fill(&f, id);
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    advance_ledgers(&f.env, TTL_EXTEND);
    f.client.settle_cycle(&id, &f.members[0]);
    assert!(min_entry_ttl(&f, id) >= LONG_PERIOD_LEDGERS);
}

// ---- #24 ------------------------------------------------------------------

/// Ledgers to skip so the instance is under its extension threshold while
/// everything the call needs is still live.
const SKIP: u32 = 300_000;

/// `test_utils::setup`, but entries that are never re-extended (token
/// balances, the reputation instance) start with enough TTL to survive `SKIP`.
fn long_lived_setup<'a>() -> Fixture<'a> {
    let env = Env::default();
    env.ledger().with_mut(|l| {
        l.min_persistent_entry_ttl = 400_000;
        l.max_entry_ttl = 6_312_000;
    });
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let rep_id = env.register(reputation::ReputationContract, ());
    let rep = reputation::ReputationContractClient::new(&env, &rep_id);
    rep.initialize(&admin);
    let circle_id = env.register(CircleContract, ());
    let client = CircleContractClient::new(&env, &circle_id);
    client.initialize(&admin, &rep_id);
    rep.set_reporter(&admin, &circle_id, &true);
    let sac = env.register_stellar_asset_contract_v2(admin);
    let token = TokenClient::new(&env, &sac.address());
    let mint = StellarAssetClient::new(&env, &sac.address());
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
        rep,
        token,
        members,
    }
}

/// Lets the instance run low, makes `call`, and asserts it was topped up.
fn assert_extends_instance(f: &Fixture, name: &str, call: impl FnOnce()) {
    f.env.ledger().with_mut(|l| l.sequence_number += SKIP);
    let ttl = || {
        f.env
            .as_contract(&f.client.address, || f.env.storage().instance().get_ttl())
    };
    assert!(ttl() < TTL_EXTEND / 2, "{name}: instance must start low");
    call();
    assert!(ttl() >= TTL_EXTEND, "{name}: instance TTL not extended");
}

#[test]
fn join_extends_the_instance() {
    let f = long_lived_setup();
    let id = create(&f, |_| {});
    assert_extends_instance(&f, "join", || f.client.join(&id, &f.members[1]));
}

#[test]
fn contribute_and_contribute_for_extend_the_instance() {
    let f = long_lived_setup();
    let id = create(&f, |_| {});
    fill(&f, id);
    let a = f.members[0].clone();
    assert_extends_instance(&f, "contribute", || f.client.contribute(&id, &a));

    let f = long_lived_setup();
    let id = create(&f, |_| {});
    fill(&f, id);
    let [a, b, _] = f.members.clone();
    assert_extends_instance(&f, "contribute_for", || {
        f.client.contribute_for(&id, &a, &b)
    });
}

#[test]
fn prepay_extends_the_instance() {
    let f = long_lived_setup();
    let id = create(&f, |_| {});
    fill(&f, id);
    let a = f.members[0].clone();
    assert_extends_instance(&f, "prepay_contribution", || {
        f.client.prepay_contribution(&id, &a, &1)
    });
}

#[test]
fn settle_and_force_skip_extend_the_instance() {
    let f = long_lived_setup();
    let id = create(&f, |_| {});
    fill(&f, id);
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    assert_extends_instance(&f, "settle_cycle", || {
        f.client.settle_cycle(&id, &f.members[0])
    });

    let f = long_lived_setup();
    let id = create(&f, |_| {});
    fill(&f, id);
    assert_extends_instance(&f, "force_skip_cycle", || f.client.force_skip_cycle(&id));
}

#[test]
fn open_circle_calls_extend_the_instance() {
    let a_circle = |change: fn(&mut CircleParams)| {
        let f = long_lived_setup();
        let id = create(&f, change);
        (f, id)
    };
    let plain: fn(&mut CircleParams) = |_| {};
    let invite_only: fn(&mut CircleParams) = |p| p.invite_only = true;

    let (f, id) = a_circle(plain);
    f.client.join(&id, &f.members[1]);
    assert_extends_instance(&f, "leave", || f.client.leave(&id, &f.members[1]));

    let (f, id) = a_circle(plain);
    f.client.join(&id, &f.members[1]);
    assert_extends_instance(&f, "remove_member", || {
        f.client.remove_member(&id, &f.members[0], &f.members[1])
    });

    let (f, id) = a_circle(plain);
    assert_extends_instance(&f, "cancel", || f.client.cancel(&id, &f.members[0]));

    let (f, id) = a_circle(|p| p.join_deadline = Some(10));
    f.env.ledger().with_mut(|l| l.timestamp = 11);
    assert_extends_instance(&f, "expire", || f.client.expire(&id));

    let (f, id) = a_circle(invite_only);
    assert_extends_instance(&f, "invite", || {
        f.client.invite(&id, &f.members[0], &f.members[1])
    });

    let (f, id) = a_circle(invite_only);
    let hash = BytesN::from_array(&f.env, &[7; 32]);
    assert_extends_instance(&f, "set_invite_code", || {
        f.client.set_invite_code(&id, &f.members[0], &hash)
    });

    let (f, id) = a_circle(plain);
    let name = Bytes::from_slice(&f.env, b"renamed");
    assert_extends_instance(&f, "update_circle_metadata", || {
        f.client
            .update_circle_metadata(&id, &f.members[0], &name, &None)
    });
}

// ---- #25 ------------------------------------------------------------------

#[test]
fn leaving_emits_the_leave_event() {
    let f = setup();
    let id = create(&f, |_| {});
    let b = f.members[1].clone();
    f.client.join(&id, &b);

    f.client.leave(&id, &b);

    // `events().all()` holds the last invocation only; filter out the token's
    // refund transfer.
    let events = f.env.events().all().filter_by_contract(&f.client.address);
    let topics: soroban_sdk::Vec<Val> = vec![
        &f.env,
        symbol_short!("circle").into_val(&f.env),
        Symbol::new(&f.env, "leave").into_val(&f.env),
    ];
    let data: Val = (id, b.clone()).into_val(&f.env);
    assert_eq!(
        events,
        vec![&f.env, (f.client.address.clone(), topics, data)]
    );
    assert!(!f.client.is_member(&id, &b));
    assert_eq!(f.token.balance(&b), 1_000, "deposit refunded");
}
