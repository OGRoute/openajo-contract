#![cfg(test)]
//! Value-conservation invariants.
//!
//! The lifecycle tests in `test` assert exact balances at specific points.
//! These assert the properties that must hold *after every state change*, so a
//! future change to settlement cannot quietly mint, burn or strand value:
//!
//! 1. Tokens are conserved: members' balances plus the contract's escrow
//!    always equal what was minted. The contract has no mint authority, so any
//!    drift means value was created or destroyed.
//! 2. Between cycles the contract escrows exactly the members' remaining
//!    deposits â€” every contribution collected has been paid out as the pot.
//! 3. A terminal circle (completed or cancelled) leaves the contract empty.

use crate::test_utils::{
    advance_past_deadline, create_full_circle, setup, Fixture, CONTRIB, DEPOSIT, PERIOD,
};

/// Total tokens held by the three members in the fixture.
fn circulating(f: &Fixture) -> i128 {
    f.members.iter().map(|m| f.token.balance(m)).sum()
}

/// Tokens escrowed by the circle contract.
fn escrowed(f: &Fixture) -> i128 {
    f.token.balance(&f.client.address)
}

/// Invariant 1: nothing is minted or burned by any contract call.
fn assert_conserved(f: &Fixture, minted: i128) {
    assert_eq!(
        circulating(f) + escrowed(f),
        minted,
        "token supply changed: members {} + escrow {} != minted {}",
        circulating(f),
        escrowed(f),
        minted
    );
}

/// Sum of every member's remaining deposit for a circle.
fn deposits_remaining(f: &Fixture, id: u32) -> i128 {
    f.members
        .iter()
        .map(|m| f.client.get_member(&id, m).deposit_remaining)
        .sum()
}

/// Invariant 2: holds only at cycle boundaries, when no contribution for an
/// unsettled cycle is sitting in escrow.
fn assert_escrow_is_only_deposits(f: &Fixture, id: u32) {
    assert_eq!(
        escrowed(f),
        deposits_remaining(f, id),
        "escrow {} does not match remaining deposits {}",
        escrowed(f),
        deposits_remaining(f, id)
    );
}

#[test]
fn supply_is_conserved_at_every_step_of_a_clean_circle() {
    let f = setup();
    let minted = circulating(&f);
    assert_eq!(escrowed(&f), 0);

    let id = create_full_circle(&f);
    assert_conserved(&f, minted);
    assert_escrow_is_only_deposits(&f, id);

    for _cycle in 0..3u32 {
        for m in f.members.iter() {
            f.client.contribute(&id, m);
            assert_conserved(&f, minted);
        }
        f.client.settle_cycle(&id, &f.members[0]);
        crate::test_utils::assert_balance_invariant(&f, id);
        assert_conserved(&f, minted);
    }

    // Completed: deposits returned, escrow empty, everyone whole again.
    assert_eq!(escrowed(&f), 0);
    assert_eq!(circulating(&f), minted);
}

#[test]
fn escrow_equals_remaining_deposits_between_cycles() {
    let f = setup();
    let minted = circulating(&f);
    let id = create_full_circle(&f);

    // Three members, three cycles: one pot of 3 x CONTRIB per cycle.
    for cycle in 0..3u32 {
        for (i, m) in f.members.iter().enumerate() {
            f.client.contribute(&id, m);
            // Mid-cycle the escrow also holds the contributions collected so far.
            assert_eq!(
                escrowed(&f),
                deposits_remaining(&f, id) + CONTRIB * (i as i128 + 1),
                "cycle {cycle}: escrow wrong after {} contributions",
                i + 1
            );
        }
        f.client.settle_cycle(&id, &f.members[0]);
        crate::test_utils::assert_balance_invariant(&f, id);
        if cycle < 2 {
            assert_escrow_is_only_deposits(&f, id);
            assert_eq!(deposits_remaining(&f, id), 3 * DEPOSIT);
        }
        assert_conserved(&f, minted);
    }

    assert_eq!(escrowed(&f), 0);
}

#[test]
fn supply_is_conserved_when_a_member_is_slashed_and_defaults() {
    let f = setup();
    let [a, b, c] = &f.members;
    let minted = circulating(&f);
    let id = create_full_circle(&f);

    // Cycle 0: c misses. The slash covers the shortfall from c's deposit, so
    // the recipient is paid in full without new tokens appearing.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, &f.members[0]);
    crate::test_utils::assert_balance_invariant(&f, id);
    assert_conserved(&f, minted);
    assert_escrow_is_only_deposits(&f, id);
    assert_eq!(
        f.client.get_member(&id, c).deposit_remaining,
        DEPOSIT - CONTRIB
    );

    // Cycle 1: c misses again with too little deposit left, so c defaults.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, &f.members[0]);
    crate::test_utils::assert_balance_invariant(&f, id);
    assert_conserved(&f, minted);

    let st = f.client.get_member(&id, c);
    assert!(st.defaulted);
    assert_eq!(st.deposit_remaining, 0);

    // Terminal state: nothing stranded in the contract, and c's loss equals
    // exactly what the other two gained.
    assert_eq!(escrowed(&f), 0);
    assert_eq!(circulating(&f), minted);
}

#[test]
fn supply_is_conserved_through_leaving_and_cancelling() {
    let f = setup();
    let [a, b, c] = &f.members;
    let minted = circulating(&f);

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
    assert_conserved(&f, minted);

    f.client.join(&id, b);
    assert_conserved(&f, minted);
    assert_eq!(escrowed(&f), 2 * DEPOSIT);

    f.client.leave(&id, b);
    assert_conserved(&f, minted);
    assert_eq!(escrowed(&f), DEPOSIT);

    f.client.join(&id, c);
    f.client.cancel(&id, a);
    assert_conserved(&f, minted);
    assert_eq!(escrowed(&f), 0);
    assert_eq!(circulating(&f), minted);
}

/// Sum of every member's prepaid balance (`prepaid_cycles * CONTRIB`), #41.
fn prepaid_total(f: &Fixture, id: u32) -> i128 {
    f.members
        .iter()
        .map(|m| f.client.get_member(&id, m).prepaid_cycles as i128 * CONTRIB)
        .sum()
}

/// Invariant 2 extended for prepayment (#41): at any moment the contract
/// escrows exactly the members' remaining deposits, plus their prepaid
/// balances, plus the contributions already collected for the unsettled
/// current cycle (including prepaid cycles applied to it).
fn assert_escrow_accounts_for_prepayment(f: &Fixture, id: u32) {
    let paid_now = f
        .members
        .iter()
        .filter(|m| f.client.has_paid(&id, m))
        .count() as i128;
    assert_eq!(
        escrowed(f),
        deposits_remaining(f, id) + prepaid_total(f, id) + paid_now * CONTRIB,
        "escrow does not match deposits + prepaid balances + current-cycle contributions"
    );
}

#[test]
fn supply_is_conserved_at_every_step_of_a_prepaid_circle() {
    let f = setup();
    let [a, b, c] = &f.members;
    let minted = circulating(&f);
    let id = create_full_circle(&f);
    assert_conserved(&f, minted);
    assert_escrow_accounts_for_prepayment(&f, id);

    // b prepays the remaining two cycles while cycle 0 is still unpaid:
    // one prepaid cycle is applied to cycle 0 immediately, one waits in
    // `prepaid_cycles`. Escrow grows by the full prepayment.
    f.client.prepay_contribution(&id, b, &2);
    assert_conserved(&f, minted);
    assert_escrow_accounts_for_prepayment(&f, id);

    // a prepays cycle 1 after paying cycle 0 directly: the prepaid cycle
    // waits in the balance until cycle 1 becomes current.
    f.client.contribute(&id, a);
    f.client.prepay_contribution(&id, a, &1);
    f.client.contribute(&id, c);
    assert_conserved(&f, minted);
    assert_escrow_accounts_for_prepayment(&f, id);

    // Cycle 0 settles; both prepaid balances are applied to cycle 1.
    f.client.settle_cycle(&id, a);
    assert_conserved(&f, minted);
    assert_escrow_accounts_for_prepayment(&f, id);

    // Cycle 1: a and b are paid via prepayment, only c acts.
    f.client.contribute(&id, c);
    assert_conserved(&f, minted);
    assert_escrow_accounts_for_prepayment(&f, id);
    f.client.settle_cycle(&id, a);
    assert_conserved(&f, minted);
    assert_escrow_accounts_for_prepayment(&f, id);

    // Cycle 2: nobody prepaid; everyone contributes in the window.
    for m in f.members.iter() {
        f.client.contribute(&id, m);
        assert_conserved(&f, minted);
        assert_escrow_accounts_for_prepayment(&f, id);
    }
    f.client.settle_cycle(&id, a);

    // Completed cleanly: no prepaid balance survives, escrow is empty and
    // supply is whole again.
    assert_eq!(
        f.client.get_circle(&id).status,
        crate::types::CircleStatus::Completed
    );
    assert_eq!(prepaid_total(&f, id), 0);
    assert_eq!(escrowed(&f), 0);
    assert_eq!(circulating(&f), minted);
    assert_conserved(&f, minted);
}

#[test]
fn supply_is_conserved_when_prepaid_cycles_are_refunded_on_early_completion() {
    let f = setup();
    let [a, b, c] = &f.members;
    let minted = circulating(&f);
    let id = create_full_circle(&f);

    // b prepays all three cycles; c never pays and defaults in cycle 1, so
    // the circle completes a cycle early and b's last prepaid cycle must
    // come back rather than strand in the contract (#41).
    f.client.prepay_contribution(&id, b, &3);
    assert_conserved(&f, minted);
    assert_escrow_accounts_for_prepayment(&f, id);

    f.client.contribute(&id, a);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);
    assert_conserved(&f, minted);
    assert_escrow_accounts_for_prepayment(&f, id);

    f.client.contribute(&id, a);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);
    assert_eq!(
        f.client.get_circle(&id).status,
        crate::types::CircleStatus::Completed
    );
    assert_eq!(prepaid_total(&f, id), 0);
    assert_eq!(escrowed(&f), 0);
    assert_eq!(circulating(&f), minted);
    assert_conserved(&f, minted);
    // c's whole deposit was slashed; b got the unused 100 back.
    assert_eq!(f.token.balance(c), 1_000 - DEPOSIT);
    assert_eq!(f.token.balance(b), 1_050);
    assert_eq!(f.token.balance(a), 1_100);
}

// ---- Property-based settlement tests ----------------------------------------
//
// The tests above replay hand-written scenarios. These generate whole circles
// (size, contribution, deposit) and a random pay/miss pattern for every member
// in every cycle, run them to a terminal state and assert the invariants.
//
// Reproducing a failure: proptest prints the minimal failing input and records
// it in `proptest-regressions/` next to this crate, which is replayed first on
// every later run, so commit that file with the fix. `PROPTEST_CASES` scales
// the case count; see docs/building/build-and-test.md.

mod generated {
    use crate::test_utils::{advance_past_deadline_sized, setup_sized, SizedFixture};
    use crate::types::CircleStatus;
    use proptest::prelude::*;

    const MINT: i128 = 100_000;

    fn circulating(f: &SizedFixture) -> i128 {
        f.members.iter().map(|m| f.token.balance(m)).sum()
    }

    fn escrowed(f: &SizedFixture) -> i128 {
        f.token.balance(&f.client.address)
    }

    /// Runs one generated circle to a terminal state. `pays[cycle][member]`
    /// says whether that member contributes in that cycle; a member that has
    /// already defaulted is skipped, as the contract forbids it paying.
    fn run(size: usize, contribution: i128, deposit: i128, pays: &[std::vec::Vec<bool>]) {
        let f = setup_sized(size, MINT);
        let minted = MINT * size as i128;
        let id = f.client.create_circle(
            &f.members[0],
            &f.token.address,
            &contribution,
            &deposit,
            &(size as u32),
            &3600,
            &None,
            &0,
            &false,
            &false,
            &0u32,
        );
        for m in f.members.iter().skip(1) {
            f.client.join(&id, m);
        }
        assert_eq!(f.client.get_circle(&id).status, CircleStatus::Active);
        assert_eq!(circulating(&f) + escrowed(&f), minted);

        // A cycle either pays out a member or ends the circle, so a circle of
        // `size` members terminates within `size` cycles.
        for (cycle, row) in pays.iter().enumerate().take(size) {
            let mut all_paid = true;
            for (i, m) in f.members.iter().enumerate() {
                if f.client.get_member(&id, m).defaulted {
                    continue;
                }
                if row[i] {
                    f.client.contribute(&id, m);
                } else {
                    all_paid = false;
                }
                assert_eq!(circulating(&f) + escrowed(&f), minted);
            }
            if !all_paid {
                advance_past_deadline_sized(&f, id);
            }
            f.client.settle_cycle(&id, &f.members[0]);
            crate::test_utils::assert_balance_invariant_sized(&f, id);
            assert_eq!(
                circulating(&f) + escrowed(&f),
                minted,
                "supply drifted after settling cycle {cycle}"
            );
            if f.client.get_circle(&id).status == CircleStatus::Completed {
                break;
            }
        }

        assert_eq!(
            f.client.get_circle(&id).status,
            CircleStatus::Completed,
            "circle did not terminate within size cycles"
        );
        assert_eq!(escrowed(&f), 0, "escrow stranded at completion");
        assert_eq!(circulating(&f), minted);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]

        #[test]
        fn random_circles_conserve_supply_and_leave_no_residual_escrow(
            size in 2usize..=6,
            contribution in 1i128..=200,
            deposit in 0i128..=500,
            pays in prop::collection::vec(prop::collection::vec(any::<bool>(), 6), 6),
        ) {
            run(size, contribution, deposit, &pays);
        }
    }
}
