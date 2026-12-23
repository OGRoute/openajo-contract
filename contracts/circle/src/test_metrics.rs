#![cfg(test)]
//! Protocol metrics events and counters (#345).

use crate::events::CircleMetrics;
use crate::test_utils::{create_full_circle, setup, Fixture};
use crate::types::CircleStatus;
use soroban_sdk::{testutils::Events as _, Event};

/// Everyone contributes for the current cycle, then the cycle settles.
/// Returns whether that settlement published a metrics event, and which.
fn contribute_and_settle(f: &Fixture, id: u32) -> std::vec::Vec<soroban_sdk::xdr::ContractEvent> {
    for m in f.members.iter() {
        if !f.client.has_paid(&id, m) {
            f.client.contribute(&id, m);
        }
    }
    f.client.settle_cycle(&id, &f.members[0]);
    f.env
        .events()
        .all()
        .filter_by_contract(&f.client.address)
        .events()
        .to_vec()
}

fn is_metrics(f: &Fixture, e: &soroban_sdk::xdr::ContractEvent, snapshot: &CircleMetrics) -> bool {
    *e == snapshot.to_xdr(&f.env, &f.client.address)
}

#[test]
fn metrics_are_off_by_default_but_counters_move() {
    let f = setup();
    assert_eq!(f.client.get_metrics().interval, 0);
    let id = create_full_circle(&f);
    assert_eq!(f.client.get_metrics().active_circles, 1);

    for cycle in 1..=3u64 {
        let events = contribute_and_settle(&f, id);
        // No event of the metrics shape is ever published while the interval is 0.
        let any = events.iter().any(|e| {
            (0..4).any(|n| {
                is_metrics(
                    &f,
                    e,
                    &CircleMetrics {
                        token: f.token.address.clone(),
                        active_circles: n,
                        total_circles: 1,
                        settlements: cycle,
                        total_locked: f.token.balance(&f.client.address),
                    },
                )
            })
        });
        assert!(!any, "no metrics event while the interval is 0");
    }

    let m = f.client.get_metrics();
    assert_eq!(m.active_circles, 0);
    assert_eq!(m.total_circles, 1);
    assert_eq!(m.settlements, 3);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);
}

#[test]
fn a_snapshot_is_emitted_every_interval_settlements() {
    let f = setup();
    f.client.set_metrics_interval(&2);
    assert_eq!(f.client.get_metrics().interval, 2);
    let id = create_full_circle(&f);

    // Settlement 1: no event. 2: event. 3: no event.
    let first = contribute_and_settle(&f, id);
    let second = contribute_and_settle(&f, id);
    let locked_after_second = f.token.balance(&f.client.address);
    let third = contribute_and_settle(&f, id);

    let snapshot = CircleMetrics {
        token: f.token.address.clone(),
        active_circles: 1,
        total_circles: 1,
        settlements: 2,
        total_locked: locked_after_second,
    };
    assert!(!first.iter().any(|e| is_metrics(&f, e, &snapshot)));
    assert!(second.iter().any(|e| is_metrics(&f, e, &snapshot)));
    assert!(!third.iter().any(|e| is_metrics(&f, e, &snapshot)));
    // Mid-rotation the contract still escrows deposits and unpaid pots.
    assert!(locked_after_second > 0);
    // A completed circle holds nothing (see test_invariants).
    assert_eq!(f.token.balance(&f.client.address), 0);
}

#[test]
fn interval_is_admin_only_and_can_be_turned_off() {
    let f = setup();
    f.client.set_metrics_interval(&5);
    let auths = f.env.auths();
    assert_eq!(auths.len(), 1);
    assert_eq!(f.client.get_config().admin, auths[0].0);

    f.client.set_metrics_interval(&0);
    assert_eq!(f.client.get_metrics().interval, 0);
}
