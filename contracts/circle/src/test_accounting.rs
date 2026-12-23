#![cfg(test)]
//! Runs the worked example from the "Deposit and slash accounting" section of
//! the crate docs. If this test needs new numbers, update that table too.

use crate::test_utils::{advance_past_deadline, funded_member, setup, CONTRIB, DEPOSIT, PERIOD};
use crate::types::CircleStatus;

#[test]
fn documented_four_member_example_with_one_default() {
    let f = setup();
    let [a, b, c] = &f.members;
    let d = &funded_member(&f);
    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &4,
        &PERIOD,
        &None,
        &0,
        &false,
        &false,
        &0,
    );
    for m in [b, c, d] {
        f.client.join(&id, m);
    }

    // Wallet balances of A, B, C and D, then the contract's escrow.
    let balances = || [a, b, c, d, &f.client.address].map(|who| f.token.balance(who));
    // A, B and C pay, D misses, and the cycle settles after its deadline.
    let settle_without_d = || {
        for m in [a, b, c] {
            f.client.contribute(&id, m);
        }
        advance_past_deadline(&f, id);
        f.client.settle_cycle(&id, a);
    };
    assert_eq!(balances(), [850, 850, 850, 850, 600]);

    // Cycle 0: the deposit covers the miss, so D stays in good standing.
    settle_without_d();
    assert_eq!(balances(), [1_150, 750, 750, 850, 500]);
    let st = f.client.get_member(&id, d);
    assert_eq!((st.deposit_remaining, st.defaulted), (50, false));

    // Cycle 1: only 50 is left to slash, so D defaults.
    settle_without_d();
    assert_eq!(balances(), [1_050, 1_000, 650, 850, 450]);
    let st = f.client.get_member(&id, d);
    assert_eq!((st.deposit_remaining, st.defaulted), (0, true));

    // Cycle 2: C receives the last pot and the deposits are refunded.
    settle_without_d();
    assert_eq!(balances(), [1_100, 1_050, 1_000, 850, 0]);
    let circle = f.client.get_circle(&id);
    assert_eq!(circle.status, CircleStatus::Completed);
    assert_eq!(circle.slashed_total, DEPOSIT);

    for m in [a, b, c] {
        let rep = f.rep.get_reputation(m);
        assert_eq!((rep.completed, rep.defaulted), (1, 0));
    }
    let rep = f.rep.get_reputation(d);
    assert_eq!((rep.completed, rep.defaulted), (0, 1));
}
