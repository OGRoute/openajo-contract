#![cfg(test)]
//! Global circle limits and keeper-driven settlement:
//! maximum circle size (#231), minimum contribution (#230), forced exit after
//! `max_misses` (#229) and `settle_if_due` (#232).

use crate::errors::Error;
use crate::test_utils::{
    advance_past_deadline, create_full_circle, params, setup, Fixture, CONTRIB, DEPOSIT, PERIOD,
};
use crate::types::{CircleParams, CircleStatus, MemberState};
use crate::MAX_CIRCLE_SIZE;
use soroban_sdk::{
    symbol_short,
    testutils::{
        Address as _, AuthorizedFunction, AuthorizedInvocation, Events, Ledger, MockAuth,
        MockAuthInvoke,
    },
    vec, Address, IntoVal, Symbol, Val, Vec,
};

/// Tries to create a circle of `size` with the fixture defaults; `None` on
/// success, otherwise the contract error.
fn try_create_sized(f: &Fixture, contribution: i128, size: u32) -> Option<soroban_sdk::Error> {
    match f.client.try_create_circle(
        &f.members[0],
        &f.token.address,
        &contribution,
        &DEPOSIT,
        &size,
        &PERIOD,
        &None,
        &0,
        &false,
        &false,
        &0u32,
    ) {
        Ok(_) => None,
        Err(Ok(e)) => Some(e),
        Err(Err(e)) => panic!("unexpected invoke error: {e:?}"),
    }
}

// ---- #231: maximum circle size ----------------------------------------------

#[test]
fn max_circle_size_is_500() {
    assert_eq!(MAX_CIRCLE_SIZE, 500);
}

#[test]
fn create_at_max_circle_size_is_accepted() {
    let f = setup();
    assert_eq!(try_create_sized(&f, CONTRIB, MAX_CIRCLE_SIZE), None);
    assert_eq!(f.client.get_circle(&0).size, MAX_CIRCLE_SIZE);
}

#[test]
fn create_above_max_circle_size_panics_bad_params() {
    let f = setup();
    assert_eq!(
        try_create_sized(&f, CONTRIB, MAX_CIRCLE_SIZE + 1),
        Some(Error::BadParams.into())
    );
    assert_eq!(f.client.total_circles(), 0);
}

#[test]
fn create_with_params_above_max_circle_size_panics_bad_params() {
    let f = setup();
    let r = f.client.try_create_circle_with_params(
        &f.members[0],
        &params(&f.env, &f.token.address, MAX_CIRCLE_SIZE + 1),
    );
    assert_eq!(r, Err(Ok(Error::BadParams.into())));
}

// ---- #230: minimum contribution ---------------------------------------------

#[test]
fn min_contribution_defaults_to_zero_and_allows_one_unit() {
    let f = setup();
    assert_eq!(f.client.get_config().min_contribution, 0);
    assert_eq!(try_create_sized(&f, 1, 3), None);
}

#[test]
fn create_at_min_contribution_is_accepted() {
    let f = setup();
    f.client.set_min_contribution(&CONTRIB);
    assert_eq!(f.client.get_config().min_contribution, CONTRIB);
    assert_eq!(try_create_sized(&f, CONTRIB, 3), None);
}

#[test]
fn create_below_min_contribution_panics_bad_params() {
    let f = setup();
    f.client.set_min_contribution(&CONTRIB);
    assert_eq!(
        try_create_sized(&f, CONTRIB - 1, 3),
        Some(Error::BadParams.into())
    );
    assert_eq!(f.client.total_circles(), 0);
    // No deposit was taken from the would-be creator.
    assert_eq!(f.token.balance(&f.members[0]), 1_000);
}

#[test]
fn create_with_params_below_min_contribution_panics_bad_params() {
    let f = setup();
    f.client.set_min_contribution(&(CONTRIB + 1));
    let r = f
        .client
        .try_create_circle_with_params(&f.members[0], &params(&f.env, &f.token.address, 3));
    assert_eq!(r, Err(Ok(Error::BadParams.into())));
}

#[test]
fn resetting_min_contribution_to_zero_removes_the_floor() {
    let f = setup();
    f.client.set_min_contribution(&CONTRIB);
    assert_eq!(try_create_sized(&f, 1, 3), Some(Error::BadParams.into()));
    f.client.set_min_contribution(&0);
    assert_eq!(try_create_sized(&f, 1, 3), None);
}

#[test]
fn min_contribution_does_not_affect_existing_circles() {
    let f = setup();
    let id = create_full_circle(&f);
    f.client.set_min_contribution(&(CONTRIB * 10));
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, &f.members[0]);
    crate::test_utils::assert_balance_invariant(&f, id);
    assert_eq!(f.client.get_circle(&id).current_cycle, 1);
}

#[test]
fn negative_min_contribution_panics_bad_params() {
    let f = setup();
    assert_eq!(
        f.client.try_set_min_contribution(&-1),
        Err(Ok(Error::BadParams.into()))
    );
    assert_eq!(f.client.get_config().min_contribution, 0);
}

#[test]
fn set_min_contribution_requires_admin_auth() {
    let f = setup();
    let admin = f.client.get_config().admin;
    f.client.set_min_contribution(&CONTRIB);
    assert_eq!(
        f.env.auths(),
        std::vec![(
            admin,
            AuthorizedInvocation {
                function: AuthorizedFunction::Contract((
                    f.client.address.clone(),
                    Symbol::new(&f.env, "set_min_contribution"),
                    (CONTRIB,).into_val(&f.env),
                )),
                sub_invocations: std::vec![],
            }
        )]
    );
}

#[test]
fn non_admin_cannot_set_min_contribution() {
    let f = setup();
    let stranger = Address::generate(&f.env);
    // Only the stranger's signature is available; the admin's is not.
    f.env.mock_auths(&[MockAuth {
        address: &stranger,
        invoke: &MockAuthInvoke {
            contract: &f.client.address,
            fn_name: "set_min_contribution",
            args: (1_000i128,).into_val(&f.env),
            sub_invokes: &[],
        },
    }]);
    assert!(f.client.try_set_min_contribution(&1_000).is_err());
    assert_eq!(f.client.get_config().min_contribution, 0);
}

// ---- #229: forced exit after max_misses ---------------------------------------

/// A 3-member circle via `create_circle_with_params`, with a deposit large
/// enough to cover two misses so that exit, not default, is what ends a
/// member's run.
const BIG_DEPOSIT: i128 = 300;

fn create_max_misses_circle(f: &Fixture, max_misses: u32) -> u32 {
    let [a, b, c] = &f.members;
    let id = f.client.create_circle_with_params(
        a,
        &CircleParams {
            token: f.token.address.clone(),
            contribution: CONTRIB,
            deposit: BIG_DEPOSIT,
            size: 3,
            period_secs: PERIOD,
            max_misses,
            min_score: None,
            max_defaults: None,
            name: soroban_sdk::Bytes::new(&f.env),
            description: None,
            invite_only: false,
            join_deadline: None,
            slash_bps: crate::MAX_SLASH_BPS,
            post_payout_lock_secs: 0,
        },
    );
    f.client.join(&id, b);
    f.client.join(&id, c);
    id
}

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

#[test]
fn max_misses_is_stored_and_defaults_to_zero() {
    let f = setup();
    let id = create_max_misses_circle(&f, 2);
    assert_eq!(f.client.get_circle(&id).max_misses, 2);
    let plain = create_full_circle(&f);
    assert_eq!(f.client.get_circle(&plain).max_misses, 0);
}

#[test]
fn member_below_max_misses_stays_in_the_circle() {
    let f = setup();
    let [a, b, c] = &f.members;
    let id = create_max_misses_circle(&f, 2);

    // Cycle 0: c misses once, one below the limit.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);
    crate::test_utils::assert_balance_invariant(&f, id);

    let st = f.client.get_member(&id, c);
    assert_eq!(st.misses, 1);
    assert!(!st.exited);
    assert!(!st.defaulted);
    assert_eq!(st.deposit_remaining, BIG_DEPOSIT - CONTRIB);
    // c is still in the rotation and can pay the next cycle.
    f.client.contribute(&id, c);
}

#[test]
fn member_at_max_misses_is_exited_with_the_rest_of_their_deposit() {
    let f = setup();
    let [a, b, c] = &f.members;
    let id = create_max_misses_circle(&f, 2);

    // Cycle 0: c misses (1 of 2); a receives.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);
    crate::test_utils::assert_balance_invariant(&f, id);

    // Cycle 1: c misses again, reaching the limit. The slash is taken first,
    // then c is exited with the remaining 100 back; b receives.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);

    // The slash, then the exit with 100 back (and no `default` event), then
    // b's payout, the summary and completion.
    let e = &f.env;
    assert_eq!(
        f.env.events().all().filter_by_contract(&f.client.address),
        vec![
            e,
            event(
                &f,
                symbol_short!("slash"),
                (id, c.clone(), CONTRIB).into_val(e)
            ),
            event(
                &f,
                symbol_short!("exited"),
                (id, c.clone(), BIG_DEPOSIT - 2 * CONTRIB).into_val(e)
            ),
            event(
                &f,
                symbol_short!("payout"),
                (id, b.clone(), 3 * CONTRIB, 1u32, 0i128).into_val(e)
            ),
            event(
                &f,
                symbol_short!("settle"),
                (
                    id,
                    1u32,
                    vec![e, a.clone(), b.clone()],
                    CONTRIB,
                    Some(b.clone())
                )
                    .into_val(e)
            ),
            // #26: each returned deposit now emits a `refund` event.
            event(
                &f,
                symbol_short!("refund"),
                (id, a.clone(), BIG_DEPOSIT).into_val(e)
            ),
            event(
                &f,
                symbol_short!("refund"),
                (id, b.clone(), BIG_DEPOSIT).into_val(e)
            ),
            event(&f, symbol_short!("complete"), id.into_val(e)),
        ]
    );
    crate::test_utils::assert_balance_invariant(&f, id);

    assert_eq!(
        f.client.get_member(&id, c),
        MemberState {
            deposit_remaining: 0,
            received: false,
            defaulted: false,
            misses: 2,
            exited: true,
            prepaid_cycles: 0,
            referrer: None,
            received_at: 0,
        }
    );
    // With c out of the rotation, a and b have both received: complete.
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);
    assert_eq!(f.client.get_circle(&id).slashed_total, 2 * CONTRIB);

    // c: deposit 300 in, 100 back. The two slashes went to the pots.
    assert_eq!(f.token.balance(c), 1_000 - BIG_DEPOSIT + 100);
    // a and b each paid 2 * 100 and received a 300 pot; deposits returned.
    assert_eq!(f.token.balance(a), 1_000 + 100);
    assert_eq!(f.token.balance(b), 1_000 + 100);
    assert_eq!(f.token.balance(&f.client.address), 0);

    // Reputation: the exit counts against c; a and b completed.
    assert_eq!(f.rep.get_reputation(c).defaulted, 1);
    assert_eq!(f.rep.get_reputation(c).completed, 0);
    assert_eq!(f.rep.get_reputation(a).completed, 1);
    assert_eq!(f.rep.get_reputation(b).completed, 1);
}

#[test]
fn exited_member_is_skipped_in_rotation_and_cannot_contribute() {
    let f = setup();
    let [a, b, c] = &f.members;
    let id = create_max_misses_circle(&f, 1);

    // Cycle 0: b misses and is exited at once (limit 1); a receives a full
    // pot that includes b's slash.
    f.client.contribute(&id, a);
    f.client.contribute(&id, c);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);

    let e = &f.env;
    assert_eq!(
        f.env.events().all().filter_by_contract(&f.client.address),
        vec![
            e,
            event(
                &f,
                symbol_short!("slash"),
                (id, b.clone(), CONTRIB).into_val(e)
            ),
            event(
                &f,
                symbol_short!("exited"),
                (id, b.clone(), BIG_DEPOSIT - CONTRIB).into_val(e)
            ),
            event(
                &f,
                symbol_short!("payout"),
                (id, a.clone(), 3 * CONTRIB, 0u32, 0i128).into_val(e)
            ),
            event(
                &f,
                symbol_short!("settle"),
                (
                    id,
                    0u32,
                    vec![e, a.clone(), c.clone()],
                    CONTRIB,
                    Some(a.clone())
                )
                    .into_val(e)
            ),
        ]
    );
    crate::test_utils::assert_balance_invariant(&f, id);
    assert!(f.client.get_member(&id, b).exited);
    assert_eq!(
        f.token.balance(b),
        1_000 - BIG_DEPOSIT + (BIG_DEPOSIT - CONTRIB)
    );

    // b is out: cannot pay, has no payout position, is not listed as unpaid,
    // and c is next in line instead.
    assert_eq!(
        f.client.try_contribute(&id, b),
        Err(Ok(Error::Exited.into()))
    );
    assert_eq!(
        f.client.try_payout_position(&id, b),
        Err(Ok(Error::Exited.into()))
    );
    assert_eq!(f.client.get_unpaid(&id), vec![&f.env, a.clone(), c.clone()]);
    assert_eq!(f.client.next_recipient(&id), Some(c.clone()));
    assert_eq!(f.client.payout_position(&id, c), 1);

    // Cycle 1: a and c pay; settles early without waiting for b.
    f.client.contribute(&id, a);
    f.client.contribute(&id, c);
    assert!(f.client.is_due(&id));
    f.client.settle_cycle(&id, a);
    crate::test_utils::assert_balance_invariant(&f, id);
    assert!(f.client.get_member(&id, c).received);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);
    assert_eq!(f.token.balance(&f.client.address), 0);
}

#[test]
fn zero_max_misses_never_exits() {
    let f = setup();
    let [a, b, c] = &f.members;
    let id = create_max_misses_circle(&f, 0);
    for _ in 0..2 {
        f.client.contribute(&id, a);
        f.client.contribute(&id, b);
        advance_past_deadline(&f, id);
        f.client.settle_cycle(&id, a);
        crate::test_utils::assert_balance_invariant(&f, id);
    }
    let st = f.client.get_member(&id, c);
    assert_eq!(st.misses, 2);
    assert!(!st.exited);
}

#[test]
fn member_whose_deposit_runs_out_at_the_limit_defaults_rather_than_exits() {
    // With the fixture deposit (150) the second miss can only be part-covered,
    // so c defaults on the same settlement that reaches the limit: there is
    // nothing left to return, and default is what is recorded.
    let f = setup();
    let [a, b, c] = &f.members;
    let id = f.client.create_circle_with_params(
        a,
        &CircleParams {
            max_misses: 2,
            ..params(&f.env, &f.token.address, 3)
        },
    );
    f.client.join(&id, b);
    f.client.join(&id, c);
    for _ in 0..2 {
        f.client.contribute(&id, a);
        f.client.contribute(&id, b);
        advance_past_deadline(&f, id);
        f.client.settle_cycle(&id, a);
        crate::test_utils::assert_balance_invariant(&f, id);
    }
    let st = f.client.get_member(&id, c);
    assert!(st.defaulted);
    assert!(!st.exited);
    assert_eq!(st.misses, 2);
    assert_eq!(f.rep.get_reputation(c).defaulted, 1);
}

// ---- #232: settle_if_due ----------------------------------------------------

/// A full 3-member circle with the given `auto_settle` and grace period.
fn create_circle_with(f: &Fixture, auto_settle: bool, grace_secs: u64) -> u32 {
    let [a, b, c] = &f.members;
    let id = f.client.create_circle_with_grace(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &PERIOD,
        &grace_secs,
        &None,
        &0,
        &auto_settle,
        &false,
        &0u32,
    );
    f.client.join(&id, b);
    f.client.join(&id, c);
    id
}

/// The events one settlement of cycle 0 emits when a and b paid and c missed:
/// c's slash, a's payout of the full pot, and the summary.
fn cycle0_settle_events(f: &Fixture, id: u32) -> Vec<(Address, Vec<Val>, Val)> {
    let [a, b, c] = &f.members;
    let e = &f.env;
    vec![
        e,
        event(
            f,
            symbol_short!("slash"),
            (id, c.clone(), CONTRIB).into_val(e),
        ),
        event(
            f,
            symbol_short!("payout"),
            (id, a.clone(), 3 * CONTRIB, 0u32, 0i128).into_val(e),
        ),
        event(
            f,
            symbol_short!("settle"),
            (
                id,
                0u32,
                vec![e, a.clone(), b.clone()],
                CONTRIB,
                Some(a.clone()),
            )
                .into_val(e),
        ),
    ]
}

#[test]
fn settle_if_due_settles_when_deadline_has_passed() {
    let f = setup();
    let [a, b, c] = &f.members;
    let id = create_circle_with(&f, true, 0);
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);

    assert!(f.client.settle_if_due(&id, a));
    let events = f.env.events().all().filter_by_contract(&f.client.address);
    crate::test_utils::assert_balance_invariant(&f, id);
    assert_eq!(events, cycle0_settle_events(&f, id));

    assert_eq!(f.client.get_circle(&id).current_cycle, 1);
    assert!(f.client.get_member(&id, a).received);
    assert_eq!(
        f.client.get_member(&id, c).deposit_remaining,
        DEPOSIT - CONTRIB
    );
}

#[test]
fn settle_if_due_emits_the_same_events_as_settle_cycle() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let auto = create_circle_with(&f, true, 0);
    let manual = create_circle_with(&f, false, 0);
    for id in [auto, manual] {
        f.client.contribute(&id, a);
        f.client.contribute(&id, b);
    }
    advance_past_deadline(&f, auto);

    f.client.settle_cycle(&manual, a);
    let from_settle_cycle = f.env.events().all().filter_by_contract(&f.client.address);
    crate::test_utils::assert_balance_invariant(&f, manual);
    assert!(f.client.settle_if_due(&auto, a));
    let from_settle_if_due = f.env.events().all().filter_by_contract(&f.client.address);
    crate::test_utils::assert_balance_invariant(&f, auto);

    assert_eq!(from_settle_cycle, cycle0_settle_events(&f, manual));
    assert_eq!(from_settle_if_due, cycle0_settle_events(&f, auto));
}

#[test]
fn settle_if_due_is_a_no_op_before_the_deadline() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let id = create_circle_with(&f, true, 0);
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    let escrow = f.token.balance(&f.client.address);

    // Exactly at the deadline is still not due (settle_cycle agrees).
    let deadline = f.client.cycle_deadline(&id);
    f.env.ledger().with_mut(|l| l.timestamp = deadline);
    assert!(!f.client.settle_if_due(&id, a));
    // `events().all()` holds the last invocation's events: none were emitted.
    let none: Vec<(Address, Vec<Val>, Val)> = vec![&f.env];
    assert_eq!(
        f.env.events().all().filter_by_contract(&f.client.address),
        none
    );
    crate::test_utils::assert_balance_invariant(&f, id);
    assert_eq!(
        f.client.try_settle_cycle(&id, a),
        Err(Ok(Error::NotDue.into()))
    );

    assert_eq!(f.client.get_circle(&id).current_cycle, 0);
    assert!(!f.client.get_member(&id, a).received);
    assert_eq!(f.token.balance(&f.client.address), escrow);
}

#[test]
fn settle_if_due_waits_out_the_grace_period() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let grace = 600;
    let id = create_circle_with(&f, true, grace);
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    let deadline = f.client.cycle_deadline(&id);

    f.env.ledger().with_mut(|l| l.timestamp = deadline + grace);
    assert!(!f.client.settle_if_due(&id, a));
    crate::test_utils::assert_balance_invariant(&f, id);
    assert_eq!(f.client.get_circle(&id).current_cycle, 0);

    f.env
        .ledger()
        .with_mut(|l| l.timestamp = deadline + grace + 1);
    assert!(f.client.settle_if_due(&id, a));
    crate::test_utils::assert_balance_invariant(&f, id);
    assert_eq!(f.client.get_circle(&id).current_cycle, 1);
}

#[test]
fn settle_if_due_is_a_no_op_when_auto_settle_is_off() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let id = create_circle_with(&f, false, 0);
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);

    assert!(!f.client.settle_if_due(&id, a));
    crate::test_utils::assert_balance_invariant(&f, id);
    assert_eq!(f.client.get_circle(&id).current_cycle, 0);
    // The cycle is due; only the opt-in is missing. settle_cycle still works.
    f.client.settle_cycle(&id, a);
    crate::test_utils::assert_balance_invariant(&f, id);
    assert_eq!(f.client.get_circle(&id).current_cycle, 1);
}

#[test]
fn settle_if_due_is_a_no_op_unless_active() {
    let f = setup();
    let [a, b, c] = &f.members;
    // Open: not everyone has joined.
    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &PERIOD,
        &None,
        &0,
        &true,
        &false,
        &0u32,
    );
    f.client.join(&id, b);
    f.env.ledger().with_mut(|l| l.timestamp = 10 * PERIOD);
    assert!(!f.client.settle_if_due(&id, a));
    crate::test_utils::assert_balance_invariant(&f, id);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Open);

    // Completed: run every cycle to the end, then crank again.
    f.client.join(&id, c);
    for _ in 0..3 {
        for m in f.members.iter() {
            f.client.contribute(&id, m);
        }
    }
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);
    advance_past_deadline(&f, id);
    assert!(!f.client.settle_if_due(&id, a));
    crate::test_utils::assert_balance_invariant(&f, id);
}

#[test]
fn settle_if_due_requires_no_auth() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let id = create_circle_with(&f, true, 0);
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    let keeper = Address::generate(&f.env);
    assert!(f.client.settle_if_due(&id, &keeper));
    crate::test_utils::assert_balance_invariant(&f, id);
    assert_eq!(f.env.auths(), std::vec![]);
}

#[test]
fn settle_if_due_pays_the_keeper_reward() {
    let f = setup();
    let [a, b, c] = &f.members;
    // 5 % of slashes to the keeper — the maximum the #218 cap allows
    // (this scenario previously used 50 %).
    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &PERIOD,
        &None,
        &0,
        &true,
        &false,
        &500u32,
    );
    f.client.join(&id, b);
    f.client.join(&id, c);
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    let keeper = Address::generate(&f.env);
    assert!(f.client.settle_if_due(&id, &keeper));
    crate::test_utils::assert_balance_invariant(&f, id);
    // c's slash is CONTRIB (100); 5 % of it is 5.
    assert_eq!(f.token.balance(&keeper), CONTRIB * 500 / 10_000);
}

#[test]
fn settle_if_due_on_unknown_circle_panics_not_found() {
    let f = setup();
    assert_eq!(
        f.client.try_settle_if_due(&999, &f.members[0]),
        Err(Ok(Error::NotFound.into()))
    );
}
