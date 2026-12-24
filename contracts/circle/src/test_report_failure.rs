#![cfg(test)]
//! #20: settlement must not depend on the reputation call succeeding. A
//! revoked reporter (or a broken reputation contract) makes the report revert,
//! but settlement has already moved money — it must finish regardless and
//! publish `report_failed` instead.

extern crate std;

use crate::test_utils::{setup, Fixture, CONTRIB, DEPOSIT, PERIOD};
use crate::types::CircleStatus;
use soroban_sdk::testutils::Events as _;
use soroban_sdk::Address;

/// How many `report_failed` events the circle published in the last invocation.
/// `events().all()` only holds the most recent invocation, so call this right
/// after the settlement under test and before any other contract call.
fn report_failures(f: &Fixture) -> usize {
    f.env
        .events()
        .all()
        .filter_by_contract(&f.client.address)
        .events()
        .iter()
        .filter(|e| std::format!("{e:?}").contains("report_failed"))
        .count()
}

/// Create a 3-member circle on the fixture's circle contract and fill it.
fn full_circle(f: &Fixture) -> (u32, Address, Address, Address) {
    let [a, b, c] = &f.members;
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
        &0,
    );
    f.client.join(&id, b);
    f.client.join(&id, c);
    (id, a.clone(), b.clone(), c.clone())
}

/// Run the circle to completion: everyone pays every cycle, so each cycle
/// settles the moment it is due. Returns the number of `report_failed` events
/// the final, completing settlement published.
fn run_to_completion(f: &Fixture, id: u32, keeper: &Address) -> usize {
    let mut failures = 0;
    for _ in 0..3 {
        for m in f.members.iter() {
            f.client.contribute(&id, m);
        }
        f.client.settle_cycle(&id, keeper);
        // Capture before the next contribute/settle overwrites the event buffer.
        failures = report_failures(f);
    }
    failures
}

#[test]
fn a_revoked_reporter_does_not_block_completion() {
    let f = setup();
    let (id, a, b, c) = full_circle(&f);

    // Revoke the circle's reporter authorization: every report now reverts.
    let admin = f.rep.get_admin();
    f.rep.set_reporter(&admin, &f.client.address, &false);

    let failures = run_to_completion(&f, id, &a);

    // The final settlement batch-reported all three completions and failed, so
    // one `report_failed` was published per member — but settlement still
    // finished and the circle completed.
    assert_eq!(failures, 3);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);

    // Nothing was recorded on the reputation contract.
    assert_eq!(f.rep.get_reputation(&a).completed, 0);
    assert_eq!(f.rep.get_reputation(&b).completed, 0);
    assert_eq!(f.rep.get_reputation(&c).completed, 0);

    // Funds are conserved: everyone paid in and was paid out in full, deposits
    // returned, and the contract holds nothing.
    assert_eq!(f.token.balance(&f.client.address), 0);
    assert_eq!(f.token.balance(&a), 1_000);
    assert_eq!(f.token.balance(&b), 1_000);
    assert_eq!(f.token.balance(&c), 1_000);
}

#[test]
fn an_authorised_reporter_records_outcomes_without_a_failure_event() {
    let f = setup();
    let (id, a, _b, _c) = full_circle(&f);

    let failures = run_to_completion(&f, id, &a);

    assert_eq!(failures, 0);
    assert_eq!(f.rep.get_reputation(&a).completed, 1);
}
