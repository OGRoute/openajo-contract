//! `Paid` flags must outlive the cycle they belong to (#17).
#![cfg(test)]

extern crate std;

use crate::{
    storage::DataKey,
    test_utils::{setup, Fixture, CONTRIB, DEPOSIT},
};
use soroban_sdk::testutils::{storage::Persistent as _, Ledger};

const WEEK: u64 = 7 * 24 * 60 * 60;
const LEDGER_SECS: u64 = 5;

fn full_circle(f: &Fixture, period_secs: u64) -> u32 {
    let [a, b, c] = &f.members;
    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &period_secs,
        &None,
        &0,
        &false,
        &false,
        &0,
    );
    f.client.join(&id, b);
    f.client.join(&id, c);
    id
}

fn advance(f: &Fixture, secs: u64) {
    f.env.ledger().with_mut(|l| {
        l.timestamp += secs;
        l.sequence_number += (secs / LEDGER_SECS) as u32;
    });
}

#[test]
fn payers_are_not_slashed_after_the_minimum_temporary_ttl_has_passed() {
    let f = setup();
    let [a, b, c] = &f.members;
    let id = full_circle(&f, WEEK);

    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    // A week of ledgers, far past the minimum temporary TTL. `c` never pays.
    advance(&f, WEEK + 1);
    assert!(f.client.has_paid(&id, a));
    f.client.settle_cycle(&id, a);

    // Pot: two contributions plus the 100 slashed from `c`.
    assert_eq!(f.token.balance(a), 1_000 - DEPOSIT - CONTRIB + 3 * CONTRIB);
    assert_eq!(f.token.balance(b), 1_000 - DEPOSIT - CONTRIB);
    assert_eq!(f.token.balance(c), 1_000 - DEPOSIT);
    assert_eq!(f.token.balance(&f.client.address), 3 * DEPOSIT - CONTRIB);
    assert_eq!(f.client.get_member(&id, a).deposit_remaining, DEPOSIT);
    assert_eq!(f.client.get_member(&id, b).deposit_remaining, DEPOSIT);
    assert_eq!(
        f.client.get_member(&id, c).deposit_remaining,
        DEPOSIT - CONTRIB
    );
}

#[test]
fn paid_flag_lifetime_follows_the_period_and_is_capped_at_the_network_maximum() {
    // The longest period a circle may have (#21) still outruns the network's
    // maximum entry TTL, so the cap below is exercised at the top of the range.
    for period in [WEEK, 60 * 24 * 60 * 60, crate::MAX_PERIOD_SECS] {
        let f = setup();
        let a = &f.members[0];
        let id = full_circle(&f, period);
        f.client.contribute(&id, a);

        let (ttl, max) = f.env.as_contract(&f.client.address, || {
            let key = DataKey::Paid(id, 0, a.clone());
            (
                f.env.storage().persistent().get_ttl(&key),
                f.env.storage().max_ttl(),
            )
        });
        let margin = u64::from(ttl_helpers::TTL_EXTEND);
        let wanted = (period / LEDGER_SECS + margin).min(u64::from(max));
        assert_eq!(u64::from(ttl), wanted, "period {period}");
    }
}
