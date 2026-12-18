#![cfg(test)]
//! Tests for #233 (CircleActivated event), #234 (zero reputation address
//! rejected at initialize), #235 (`get_deposit_remaining` view) and #236
//! (`get_circles` pagination / `has_more`).

extern crate std;

use crate::errors::Error;
use crate::test_utils::{
    advance_past_deadline, create_full_circle, setup, Fixture, CONTRIB, DEPOSIT, PERIOD,
};
use crate::types::CircleStatus;
use crate::{CircleContract, CircleContractClient, MAX_PAGE_SIZE};
use soroban_sdk::testutils::{Address as _, Events as _, Ledger as _};
use soroban_sdk::{symbol_short, vec, Address, Env, IntoVal, Symbol, TryFromVal, Val, Vec};

// ---- helpers ---------------------------------------------------------------

/// One `circle` event as `env.events()` reports it.
fn event(f: &Fixture, action: Symbol, data: Val) -> (Address, Vec<Val>, Val) {
    (
        f.client.address.clone(),
        vec![
            &f.env,
            symbol_short!("circle").into_val(&f.env),
            action.into_val(&f.env),
        ],
        data,
    )
}

fn create_open(f: &Fixture, deposit: i128) -> u32 {
    f.client.create_circle(
        &f.members[0],
        &f.token.address,
        &CONTRIB,
        &deposit,
        &3,
        &PERIOD,
        &None,
        &0,
        &false,
        &false,
        &0u32,
    )
}

/// The ids of one `get_circles*` page, in page order.
fn page_ids(page: &Vec<(u32, crate::types::Circle)>) -> std::vec::Vec<u32> {
    let mut ids = std::vec::Vec::new();
    for i in 0..page.len() {
        ids.push(page.get(i).unwrap().0);
    }
    ids
}

// ---- #233: CircleActivated event -------------------------------------------

#[test]
fn circle_activated_emitted_when_last_member_joins() {
    let f = setup();
    let [a, b, c] = &f.members;
    f.env.ledger().with_mut(|l| l.timestamp = 5_000);
    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &PERIOD,
        &None,
        &0,
        &false,
        &false,
        &0u32,
    );
    f.client.join(&id, b);

    // Not yet full: only the `join` event, no activation.
    let events = f.env.events().all().filter_by_contract(&f.client.address);
    assert_eq!(
        events,
        vec![
            &f.env,
            event(&f, symbol_short!("join"), (id, b.clone()).into_val(&f.env)),
        ]
    );
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Open);

    // Last member joins (via `join_circle`): join, legacy `start`, then the
    // dedicated `circle_activated` with (circle_id, started_at, member_count).
    f.client.join_circle(&id, c, &None);
    let events = f.env.events().all().filter_by_contract(&f.client.address);
    let e = &f.env;
    assert_eq!(
        events,
        vec![
            e,
            event(&f, symbol_short!("join"), (id, c.clone()).into_val(e)),
            event(&f, symbol_short!("start"), id.into_val(e)),
            event(
                &f,
                Symbol::new(e, "circle_activated"),
                (id, 5_000u64, 3u32).into_val(e)
            ),
        ]
    );

    let circle = f.client.get_circle(&id);
    assert_eq!(circle.status, CircleStatus::Active);
    assert_eq!(circle.started_at, 5_000);
}

#[test]
fn circle_activated_started_at_honours_scheduled_start() {
    let f = setup();
    let [a, b, c] = &f.members;
    f.env.ledger().with_mut(|l| l.timestamp = 5_000);
    // Scheduled start is in the future, so the effective `started_at` (and
    // the event's) is the scheduled time, not the join time.
    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &PERIOD,
        &None,
        &9_000,
        &false,
        &false,
        &0u32,
    );
    f.client.join(&id, b);
    f.client.join(&id, c);

    let events = f.env.events().all().filter_by_contract(&f.client.address);
    let e = &f.env;
    assert_eq!(
        events,
        vec![
            e,
            event(&f, symbol_short!("join"), (id, c.clone()).into_val(e)),
            event(&f, symbol_short!("start"), id.into_val(e)),
            event(
                &f,
                Symbol::new(e, "circle_activated"),
                (id, 9_000u64, 3u32).into_val(e)
            ),
        ]
    );
    assert_eq!(f.client.get_circle(&id).started_at, 9_000);
}

// ---- #234: zero reputation address rejected at initialize ------------------

fn assert_not_initialized(client: &CircleContractClient) {
    match client.try_get_config() {
        Err(Ok(e)) => assert_eq!(e, Error::NotInitialized.into()),
        other => panic!("expected NotInitialized error, got is_ok={}", other.is_ok()),
    }
}

fn fresh_circle(env: &Env) -> CircleContractClient<'_> {
    let id = env.register(CircleContract, ());
    CircleContractClient::new(env, &id)
}

/// The all-zero contract address, built from raw XDR rather than a strkey
/// literal so the test does not just mirror the implementation's constant.
fn zero_contract(env: &Env) -> Address {
    use soroban_sdk::xdr::{ContractId, Hash, ScAddress};
    Address::try_from_val(env, &ScAddress::Contract(ContractId(Hash([0u8; 32])))).unwrap()
}

/// The all-zero account address, built from raw XDR (see `zero_contract`).
fn zero_account(env: &Env) -> Address {
    use soroban_sdk::xdr::{AccountId, PublicKey, ScAddress, Uint256};
    Address::try_from_val(
        env,
        &ScAddress::Account(AccountId(PublicKey::PublicKeyTypeEd25519(Uint256(
            [0u8; 32],
        )))),
    )
    .unwrap()
}

#[test]
fn initialize_with_zero_contract_reputation_panics_bad_params() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let client = fresh_circle(&env);

    assert_eq!(
        client.try_initialize(&admin, &zero_contract(&env)),
        Err(Ok(Error::BadParams.into()))
    );
    // Nothing was stored: the contract is still uninitialized...
    assert_not_initialized(&client);
    // ...so initializing afterwards with a real address still works.
    let reputation = Address::generate(&env);
    client.initialize(&admin, &reputation);
    assert_eq!(client.get_config().reputation, reputation);
}

#[test]
fn initialize_with_zero_account_reputation_panics_bad_params() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let client = fresh_circle(&env);

    assert_eq!(
        client.try_initialize(&admin, &zero_account(&env)),
        Err(Ok(Error::BadParams.into()))
    );
    assert_not_initialized(&client);
}

// ---- #235: get_deposit_remaining -------------------------------------------

#[test]
fn get_deposit_remaining_matches_member_state_after_slashes() {
    let f = setup();
    let [a, _b, c] = &f.members;
    let id = create_full_circle(&f);

    // Fresh circle: the full deposit is still at risk, exactly as
    // `get_member` reports it.
    assert_eq!(f.client.get_deposit_remaining(&id, c), DEPOSIT);
    assert_eq!(
        f.client.get_deposit_remaining(&id, c),
        f.client.get_member(&id, c).deposit_remaining
    );

    // Cycle 0: c misses, slashed one contribution (150 -> 50).
    f.client.contribute(&id, a);
    f.client.contribute(&id, &f.members[1]);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);
    assert_eq!(f.client.get_deposit_remaining(&id, c), DEPOSIT - CONTRIB);
    assert_eq!(
        f.client.get_deposit_remaining(&id, c),
        f.client.get_member(&id, c).deposit_remaining
    );
    // Payers (and their deposits) are untouched by the slash.
    assert_eq!(f.client.get_deposit_remaining(&id, a), DEPOSIT);

    // Cycle 1: c misses again, the remaining 50 is slashed and c defaults
    // with nothing left at risk.
    f.client.contribute(&id, a);
    f.client.contribute(&id, &f.members[1]);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);
    assert!(f.client.get_member(&id, c).defaulted);
    assert_eq!(f.client.get_deposit_remaining(&id, c), 0);
}

#[test]
fn get_deposit_remaining_is_zero_for_unknown_circle_and_member() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    let id = create_full_circle(&f);
    let stranger = Address::generate(&f.env);

    // Unknown member of a known circle, and known member of an unknown
    // circle: 0, not a panic.
    assert_eq!(f.client.get_deposit_remaining(&id, &stranger), 0);
    assert_eq!(f.client.get_deposit_remaining(&999, a), 0);
    assert_eq!(f.client.get_deposit_remaining(&999, &stranger), 0);
}

#[test]
fn get_deposit_remaining_is_zero_after_leaving() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &PERIOD,
        &None,
        &0,
        &false,
        &false,
        &0u32,
    );
    f.client.join(&id, b);
    assert_eq!(f.client.get_deposit_remaining(&id, b), DEPOSIT);

    // Leaving deletes the member record (and refunds the deposit): the
    // view reports 0, like any other non-member.
    f.client.leave(&id, b);
    assert_eq!(f.client.get_deposit_remaining(&id, b), 0);
}

#[test]
fn get_deposit_remaining_does_not_extend_ttl() {
    use soroban_sdk::testutils::storage::Persistent as _;
    let f = setup();
    let [a, _b, c] = &f.members;
    let _ = a;
    let id = create_full_circle(&f);
    let key = crate::storage::DataKey::Member(id, c.clone());

    let ttl_of = |f: &Fixture| {
        f.env.as_contract(&f.client.address, || {
            f.env.storage().persistent().get_ttl(&key)
        })
    };
    let before = ttl_of(&f);
    assert_eq!(f.client.get_deposit_remaining(&id, c), DEPOSIT);
    assert_eq!(ttl_of(&f), before, "read-only view must not extend TTL");
}

// ---- #236: get_circles pagination ------------------------------------------

#[test]
fn get_circles_paged_walks_cancelled_circles_without_short_pages() {
    let f = setup();
    let a = &f.members[0];

    // Five Open circles (ids 0..5); cancel the middle one.
    let mut ids = std::vec::Vec::new();
    for _ in 0..5 {
        ids.push(create_open(&f, DEPOSIT));
    }
    assert_eq!(ids, std::vec![0, 1, 2, 3, 4]);
    f.client.cancel(&ids[2], a);

    // Page size 2: the cancelled circle stays in its page (ids are dense,
    // cancellation does not delete the entry), so every page is full until
    // the last one, and `has_more` flips only at the end.
    let (page, has_more) = f.client.get_circles_paged(&0, &2);
    assert_eq!(page_ids(&page), std::vec![0, 1]);
    assert!(has_more);

    let (page, has_more) = f.client.get_circles_paged(&2, &2);
    assert_eq!(page_ids(&page), std::vec![2, 3]);
    assert!(has_more);
    assert_eq!(
        page.get(0).unwrap().1.status,
        CircleStatus::Cancelled,
        "cancelled circle is returned in-page, marked Cancelled"
    );

    let (page, has_more) = f.client.get_circles_paged(&4, &2);
    assert_eq!(page_ids(&page), std::vec![4]);
    assert!(!has_more, "short final page: range exhausted");

    let (page, has_more) = f.client.get_circles_paged(&5, &2);
    assert_eq!(page.len(), 0);
    assert!(!has_more);

    // The legacy view returns the same pages without the flag.
    assert_eq!(page_ids(&f.client.get_circles(&1, &3)), std::vec![1, 2, 3]);
    assert_eq!(page_ids(&f.client.get_circles(&4, &3)), std::vec![4]);
}

#[test]
fn get_circles_paged_zero_limit_and_past_the_end() {
    let f = setup();
    for _ in 0..3 {
        create_open(&f, 0);
    }

    // limit = 0: empty page, but `has_more` still reports that ids remain.
    let (page, has_more) = f.client.get_circles_paged(&0, &0);
    assert_eq!(page.len(), 0);
    assert!(has_more);
    let (page, has_more) = f.client.get_circles_paged(&3, &0);
    assert_eq!(page.len(), 0);
    assert!(!has_more);

    // start at or past the end: empty page, no more pages, no panic.
    let (page, has_more) = f.client.get_circles_paged(&3, &10);
    assert_eq!(page.len(), 0);
    assert!(!has_more);
    let (page, has_more) = f.client.get_circles_paged(&999, &10);
    assert_eq!(page.len(), 0);
    assert!(!has_more);
    assert_eq!(f.client.get_circles(&999, &10).len(), 0);
}

#[test]
fn get_circles_paged_caps_limit_at_max_page_size() {
    let f = setup();
    // Zero-deposit circles so the fixture balance covers > MAX_PAGE_SIZE.
    let total = MAX_PAGE_SIZE + 5;
    for _ in 0..total {
        create_open(&f, 0);
    }
    assert_eq!(f.client.total_circles(), total);

    // Asking for more than the cap returns exactly one capped page, and
    // `has_more` correctly reports the remainder.
    let (page, has_more) = f.client.get_circles_paged(&0, &u32::MAX);
    assert_eq!(page.len(), MAX_PAGE_SIZE);
    assert!(has_more);
    assert_eq!(page_ids(&page).first(), Some(&0));
    assert_eq!(page_ids(&page).last(), Some(&(MAX_PAGE_SIZE - 1)));

    let (page, has_more) = f.client.get_circles_paged(&MAX_PAGE_SIZE, &u32::MAX);
    assert_eq!(page.len(), 5);
    assert!(!has_more);

    // Sanity: with no circles at all, the first page is empty and final.
    let f = setup();
    let (page, has_more) = f.client.get_circles_paged(&0, &10);
    assert_eq!(page.len(), 0);
    assert!(!has_more);
}
