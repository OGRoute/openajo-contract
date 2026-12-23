#![cfg(test)]
//! Tests for #38 (invite-only allow-list), #39 (`max_defaults` reputation
//! gate), #40 (`contribute_for` sponsored contributions) and #41
//! (`prepay_contribution` prepaid cycles).

extern crate std;

use crate::errors::Error;
use crate::test_utils::{
    advance_past_deadline, create_full_circle, funded_member, params, setup, Fixture, CONTRIB,
    DEPOSIT, PERIOD,
};
use crate::types::CircleStatus;
use soroban_sdk::{
    symbol_short,
    testutils::{AuthorizedFunction, AuthorizedInvocation, Events},
    vec, Address, BytesN, IntoVal, Symbol, Val, Vec,
};

/// Record `n` defaults for `member` through the fixture's authorized
/// reporter (the circle contract), as settlement would after a default.
fn award_defaults(f: &Fixture, member: &Address, n: u32) {
    for _ in 0..n {
        f.rep.report_default(&f.client.address, member, &0u64);
    }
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

// ---- #38: invite-only circles with a creator-managed allow-list -------------

fn invite_only_circle(f: &Fixture, size: u32) -> u32 {
    let mut p = params(&f.env, &f.token.address, size);
    p.invite_only = true;
    f.client.create_circle_with_params(&f.members[0], &p)
}

#[test]
fn invited_member_can_join_invite_only_circle_and_invite_is_consumed() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let id = invite_only_circle(&f, 3);

    assert!(!f.client.is_invited(&id, b));
    f.client.invite(&id, a, b);
    assert!(f.client.is_invited(&id, b));
    // Re-inviting before joining is idempotent.
    f.client.invite(&id, a, b);
    assert!(f.client.is_invited(&id, b));

    f.client.join(&id, b);
    assert!(f.client.is_member(&id, b));
    // The invitation was single-use: joining consumed it.
    assert!(!f.client.is_invited(&id, b));
}

#[test]
fn uninvited_member_is_rejected_from_invite_only_circle() {
    let f = setup();
    let [_a, b, _c] = &f.members;
    let id = invite_only_circle(&f, 3);

    assert_eq!(f.client.try_join(&id, b), Err(Ok(Error::NotInvited.into())));
    assert_eq!(
        f.client.try_join_circle(&id, b, &None),
        Err(Ok(Error::NotInvited.into()))
    );
    let wrong_code = Some(BytesN::from_array(&f.env, &[7; 32]));
    assert_eq!(
        f.client.try_join_circle(&id, b, &wrong_code),
        Err(Ok(Error::NotInvited.into()))
    );
    assert!(!f.client.is_member(&id, b));
    // No deposit was escrowed for the rejected join.
    assert_eq!(f.token.balance(b), 1_000);
}

#[test]
fn only_the_creator_can_invite() {
    let f = setup();
    let [_a, b, c] = &f.members;
    let id = invite_only_circle(&f, 3);

    assert_eq!(
        f.client.try_invite(&id, b, c),
        Err(Ok(Error::NotCreator.into()))
    );
    assert!(!f.client.is_invited(&id, c));
}

#[test]
fn invite_rejected_on_open_and_non_invite_only_circles() {
    let f = setup();
    let [a, b, c] = &f.members;

    // Not invite-only: there is no allow-list to manage.
    let plain = f
        .client
        .create_circle_with_params(a, &params(&f.env, &f.token.address, 3));
    assert_eq!(
        f.client.try_invite(&plain, a, b),
        Err(Ok(Error::BadStatus.into()))
    );

    // Invite-only but already Active (full): nobody can join any more, so
    // inviting is meaningless and rejected.
    let id = invite_only_circle(&f, 2);
    f.client.invite(&id, a, b);
    f.client.join(&id, b);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Active);
    assert_eq!(
        f.client.try_invite(&id, a, c),
        Err(Ok(Error::BadStatus.into()))
    );

    // The creator is already member 0 and cannot be invited.
    let open = invite_only_circle(&f, 3);
    assert_eq!(
        f.client.try_invite(&open, a, a),
        Err(Ok(Error::AlreadyMember.into()))
    );
}

#[test]
fn invited_member_needs_no_code_when_a_code_hash_is_also_set() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let id = invite_only_circle(&f, 2);
    let code = BytesN::from_array(&f.env, &[9; 32]);
    let code_hash = f.env.crypto().sha256(&code.to_bytes()).to_bytes();
    f.client.set_invite_code(&id, a, &code_hash);

    // Without an invitation the code flow still applies (and rejects).
    assert_eq!(
        f.client.try_join(&id, b),
        Err(Ok(Error::Unauthorized.into()))
    );
    // With an invitation, joining with no code at all succeeds.
    f.client.invite(&id, a, b);
    f.client.join(&id, b);
    assert!(f.client.is_member(&id, b));
}

// ---- #39: optional reputation gate on defaults -------------------------------

#[test]
fn join_reverts_when_defaults_exceed_max_defaults_and_clean_member_joins() {
    let f = setup();
    let [a, b, c] = &f.members;
    award_defaults(&f, b, 1);
    assert_eq!(f.rep.get_reputation(b).defaulted, 1);

    let mut p = params(&f.env, &f.token.address, 3);
    p.max_defaults = Some(0);
    let id = f.client.create_circle_with_params(a, &p);
    assert_eq!(f.client.get_circle(&id).max_defaults, Some(0));

    assert_eq!(
        f.client.try_join(&id, b),
        Err(Ok(Error::TooManyDefaults.into()))
    );
    assert!(!f.client.is_member(&id, b));
    assert_eq!(f.token.balance(b), 1_000);

    // A clean address joins the same circle without trouble.
    f.client.join(&id, c);
    assert!(f.client.is_member(&id, c));
}

#[test]
fn join_allows_member_at_exactly_max_defaults() {
    let f = setup();
    let [a, b, _c] = &f.members;
    award_defaults(&f, b, 2);

    let mut p = params(&f.env, &f.token.address, 2);
    p.max_defaults = Some(2);
    let id = f.client.create_circle_with_params(a, &p);

    f.client.join(&id, b);
    assert!(f.client.is_member(&id, b));
}

#[test]
fn no_max_defaults_gate_allows_a_defaulted_member() {
    let f = setup();
    let [a, b, _c] = &f.members;
    award_defaults(&f, b, 3);

    // `max_defaults: None` (the default) is the open base layer: recorded
    // defaults are visible via `reputation` but gate nothing.
    let p = params(&f.env, &f.token.address, 2);
    let id = f.client.create_circle_with_params(a, &p);
    assert_eq!(f.client.get_circle(&id).max_defaults, None);

    f.client.join(&id, b);
    assert!(f.client.is_member(&id, b));
}

// ---- #40: contribute_for -------------------------------------------------------

fn invocation(
    contract: &Address,
    fn_name: &str,
    args: Vec<Val>,
    sub_invocations: std::vec::Vec<AuthorizedInvocation>,
) -> AuthorizedInvocation {
    AuthorizedInvocation {
        function: AuthorizedFunction::Contract((
            contract.clone(),
            Symbol::new(contract.env(), fn_name),
            args,
        )),
        sub_invocations,
    }
}

fn transfer_invocation(f: &Fixture, from: &Address, amount: i128) -> AuthorizedInvocation {
    invocation(
        &f.token.address,
        "transfer",
        (from.clone(), f.client.address.clone(), amount).into_val(&f.env),
        std::vec![],
    )
}

#[test]
fn contribute_for_charges_the_payer_and_marks_the_member_paid() {
    let f = setup();
    let [a, b, c] = &f.members;
    let sponsor = funded_member(&f);
    let id = create_full_circle(&f);
    assert_eq!(f.token.balance(&sponsor), 1_000);
    assert_eq!(f.token.balance(b), 1_000 - DEPOSIT);

    f.client.contribute_for(&id, &sponsor, b);

    // The sponsor funded it; the member's balance did not move, but the
    // member is the one marked paid for this cycle.
    assert_eq!(f.token.balance(&sponsor), 1_000 - CONTRIB);
    assert_eq!(f.token.balance(b), 1_000 - DEPOSIT);
    assert!(f.client.has_paid(&id, b));
    assert!(f.client.get_member_contributed(&id, b));

    // The cycle then settles normally with the sponsored contribution in
    // the pot.
    f.client.contribute(&id, a);
    f.client.contribute(&id, c);
    f.client.settle_cycle(&id, a);
    assert_eq!(f.token.balance(a), 1_000 - DEPOSIT - CONTRIB + 3 * CONTRIB);
    assert_eq!(f.token.balance(&sponsor), 1_000 - CONTRIB);
}

#[test]
fn contribute_for_emits_an_event_naming_both_addresses() {
    let f = setup();
    let [_a, b, _c] = &f.members;
    let sponsor = funded_member(&f);
    let id = create_full_circle(&f);

    f.client.contribute_for(&id, &sponsor, b);

    // The last invocation emitted exactly two circle events: the plain
    // `contrib` for the credited member (so existing indexer consumers
    // keep working unchanged) and `contrib_for` naming both addresses.
    let e = &f.env;
    assert_eq!(
        f.env.events().all().filter_by_contract(&f.client.address),
        vec![
            e,
            event(
                &f,
                symbol_short!("contrib"),
                (id, b.clone(), 0u32).into_val(e)
            ),
            event(
                &f,
                Symbol::new(e, "contrib_for"),
                (id, sponsor.clone(), b.clone(), 0u32).into_val(e)
            ),
        ]
    );
}

/// Builds a size-4 circle in which `d` defaults over the first two cycles
/// while the circle stays Active (a, b and c are still owed payouts).
fn circle_with_defaulted_fourth(f: &Fixture) -> (u32, Address) {
    let [a, b, c] = &f.members;
    let d = funded_member(f);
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
        &0u32,
    );
    f.client.join(&id, b);
    f.client.join(&id, c);
    f.client.join(&id, &d);
    for _ in 0..2 {
        for m in [a, b, c] {
            f.client.contribute(&id, m);
        }
        advance_past_deadline(f, id);
        f.client.settle_cycle(&id, a);
    }
    assert!(f.client.get_member(&id, &d).defaulted);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Active);
    (id, d)
}

#[test]
fn contribute_for_a_defaulted_member_is_rejected_and_the_payer_is_not_charged() {
    let f = setup();
    let sponsor = funded_member(&f);
    let (id, d) = circle_with_defaulted_fourth(&f);
    assert_eq!(f.token.balance(&sponsor), 1_000);

    assert_eq!(
        f.client.try_contribute_for(&id, &sponsor, &d),
        Err(Ok(Error::Defaulted.into()))
    );
    assert_eq!(f.token.balance(&sponsor), 1_000);
}

#[test]
fn contribute_for_rejects_a_member_who_already_paid() {
    let f = setup();
    let [_a, b, _c] = &f.members;
    let sponsor = funded_member(&f);
    let id = create_full_circle(&f);

    f.client.contribute(&id, b);
    assert_eq!(
        f.client.try_contribute_for(&id, &sponsor, b),
        Err(Ok(Error::AlreadyPaid.into()))
    );
    assert_eq!(f.token.balance(&sponsor), 1_000);
}

#[test]
fn contribute_for_requires_payer_auth_and_no_member_auth() {
    let f = setup();
    let [_a, b, _c] = &f.members;
    let sponsor = funded_member(&f);
    let id = create_full_circle(&f);

    f.client.contribute_for(&id, &sponsor, b);
    assert_eq!(
        f.env.auths(),
        std::vec![(
            sponsor.clone(),
            invocation(
                &f.client.address,
                "contribute_for",
                (id, sponsor.clone(), b.clone()).into_val(&f.env),
                std::vec![transfer_invocation(&f, &sponsor, CONTRIB)],
            )
        )]
    );
}

// ---- #41: prepay contributions for several cycles ----------------------------

#[test]
fn prepay_covers_current_and_future_cycles_without_further_contribute_calls() {
    let f = setup();
    let [a, b, c] = &f.members;
    let id = create_full_circle(&f);

    // b funds all three cycles up front: cycle 0 is marked paid at once,
    // cycles 1 and 2 wait in `prepaid_cycles`.
    f.client.prepay_contribution(&id, b, &3);
    assert_eq!(f.token.balance(b), 1_000 - DEPOSIT - 3 * CONTRIB);
    assert!(f.client.has_paid(&id, b));
    assert_eq!(f.client.get_prepaid_cycles(&id, b), 2);
    assert_eq!(f.client.get_member(&id, b).prepaid_cycles, 2);

    // Cycle 0 settles with only a and c acting; b's prepayment for cycle 1
    // is applied as the cycle advances.
    f.client.contribute(&id, a);
    f.client.contribute(&id, c);
    f.client.settle_cycle(&id, a);
    assert_eq!(f.client.get_circle(&id).current_cycle, 1);
    assert!(f.client.has_paid(&id, b));
    assert_eq!(f.client.get_prepaid_cycles(&id, b), 1);
    assert_eq!(
        f.client.get_unpaid(&id),
        soroban_sdk::vec![&f.env, a.clone(), c.clone()]
    );

    // Cycle 1 likewise; cycle 2's prepaid is applied on advancement.
    f.client.contribute(&id, a);
    f.client.contribute(&id, c);
    f.client.settle_cycle(&id, a);
    assert_eq!(f.client.get_circle(&id).current_cycle, 2);
    assert!(f.client.has_paid(&id, b));
    assert_eq!(f.client.get_prepaid_cycles(&id, b), 0);

    // Cycle 2 completes the circle. Nobody was ever slashed: a prepaid
    // cycle counted as paid in every window.
    f.client.contribute(&id, a);
    f.client.contribute(&id, c);
    f.client.settle_cycle(&id, a);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);
    assert_eq!(f.client.get_circle(&id).slashed_total, 0);
    for m in f.members.iter() {
        assert_eq!(f.token.balance(m), 1_000);
        assert_eq!(f.client.get_member(&id, m).prepaid_cycles, 0);
        assert_eq!(f.client.get_member(&id, m).deposit_remaining, 0);
    }
    assert_eq!(f.token.balance(&f.client.address), 0);
}

#[test]
fn prepay_after_paying_the_current_cycle_funds_the_next_one() {
    let f = setup();
    let [a, b, c] = &f.members;
    let id = create_full_circle(&f);

    // b pays cycle 0 normally, then prepays cycle 1.
    f.client.contribute(&id, b);
    f.client.prepay_contribution(&id, b, &1);
    assert_eq!(f.token.balance(b), 1_000 - DEPOSIT - 2 * CONTRIB);
    assert_eq!(f.client.get_prepaid_cycles(&id, b), 1);

    f.client.contribute(&id, a);
    f.client.contribute(&id, c);
    f.client.settle_cycle(&id, a);
    // Cycle 1 opens with b's prepaid cycle already applied.
    assert!(f.client.has_paid(&id, b));
    assert_eq!(f.client.get_prepaid_cycles(&id, b), 0);

    f.client.contribute(&id, a);
    f.client.contribute(&id, c);
    f.client.settle_cycle(&id, a);
    for m in [a, b, c] {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, a);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);
    for m in f.members.iter() {
        assert_eq!(f.token.balance(m), 1_000);
    }
}

#[test]
fn prepay_rejects_zero_cycles_and_more_cycles_than_the_circle_has_left() {
    let f = setup();
    let [_a, b, _c] = &f.members;
    let id = create_full_circle(&f);

    assert_eq!(
        f.client.try_prepay_contribution(&id, b, &0),
        Err(Ok(Error::BadParams.into()))
    );
    // A size-3 circle at cycle 0 has exactly 3 cycles left.
    assert_eq!(
        f.client.try_prepay_contribution(&id, b, &4),
        Err(Ok(Error::BadParams.into()))
    );
    assert_eq!(f.token.balance(b), 1_000 - DEPOSIT);
    assert_eq!(f.client.get_prepaid_cycles(&id, b), 0);
    assert!(!f.client.has_paid(&id, b));
}

#[test]
fn prepay_top_up_cannot_exceed_the_remaining_cycles() {
    let f = setup();
    let [_a, b, _c] = &f.members;
    let id = create_full_circle(&f);

    // Funds cycles 0 (now) and 1 (prepaid balance of 1).
    f.client.prepay_contribution(&id, b, &2);
    assert_eq!(f.client.get_prepaid_cycles(&id, b), 1);
    // Two more would fund 1 (stored) + 2 (new, current already paid) = 3
    // future cycles, but only cycle 2 is left after the current one.
    assert_eq!(
        f.client.try_prepay_contribution(&id, b, &2),
        Err(Ok(Error::BadParams.into()))
    );
    // One more exactly fills the circle.
    f.client.prepay_contribution(&id, b, &1);
    assert_eq!(f.client.get_prepaid_cycles(&id, b), 2);
    assert_eq!(f.token.balance(b), 1_000 - DEPOSIT - 3 * CONTRIB);
}

#[test]
fn prepay_on_an_open_circle_reverts_bad_status() {
    let f = setup();
    let [a, _b, _c] = &f.members;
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
    assert_eq!(
        f.client.try_prepay_contribution(&id, a, &1),
        Err(Ok(Error::BadStatus.into()))
    );
}

#[test]
fn defaulted_member_cannot_prepay() {
    let f = setup();
    let (id, d) = circle_with_defaulted_fourth(&f);
    assert_eq!(
        f.client.try_prepay_contribution(&id, &d, &1),
        Err(Ok(Error::Defaulted.into()))
    );
    assert_eq!(f.client.get_member(&id, &d).prepaid_cycles, 0);
}

#[test]
fn unused_prepaid_cycles_are_refunded_when_the_circle_ends_early() {
    let f = setup();
    let [a, b, c] = &f.members;
    let id = create_full_circle(&f);

    // b prepays all 3 cycles; c never pays and defaults in cycle 1, so the
    // circle completes after cycle 1 and b's cycle-2 prepayment (100) is
    // never consumed by a settlement.
    f.client.prepay_contribution(&id, b, &3);
    f.client.contribute(&id, a);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);
    // a received 300 (a + b prepaid + c's 100 slash); b's cycle-1 prepaid
    // was applied on advancement.
    assert_eq!(f.client.get_prepaid_cycles(&id, b), 1);
    assert_eq!(f.token.balance(a), 1_000 - DEPOSIT - CONTRIB + 3 * CONTRIB);

    f.client.contribute(&id, a);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);
    // Capture now: `events().all()` only holds the last invocation's events.
    let settle_events = f.env.events().all().filter_by_contract(&f.client.address);

    // Cycle 1: c's last 50 is slashed and c defaults; b receives 250 and
    // the circle completes, refunding b's unused prepaid cycle.
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);
    assert!(f.client.get_member(&id, c).defaulted);
    assert_eq!(f.client.get_member(&id, b).prepaid_cycles, 0);
    // The final settlement's events, in order: c slashed and defaulted,
    // b paid the 250 pot, the settle summary, b's unused prepaid cycle
    // refunded, and completion.
    let e = &f.env;
    assert_eq!(
        settle_events,
        vec![
            e,
            event(
                &f,
                symbol_short!("slash"),
                (id, c.clone(), DEPOSIT - CONTRIB).into_val(e)
            ),
            event(&f, symbol_short!("default"), (id, c.clone()).into_val(e)),
            event(
                &f,
                symbol_short!("payout"),
                (id, b.clone(), 250i128, 1u32, 0i128).into_val(e)
            ),
            event(
                &f,
                symbol_short!("settle"),
                (
                    id,
                    1u32,
                    soroban_sdk::vec![e, a.clone(), b.clone()],
                    DEPOSIT - CONTRIB,
                    Some(b.clone())
                )
                    .into_val(e)
            ),
            // #26: a's and b's returned deposits each emit a `refund` event.
            event(
                &f,
                symbol_short!("refund"),
                (id, a.clone(), DEPOSIT).into_val(e)
            ),
            event(
                &f,
                symbol_short!("refund"),
                (id, b.clone(), DEPOSIT).into_val(e)
            ),
            event(
                &f,
                Symbol::new(e, "prepaid_refunded"),
                (id, b.clone(), CONTRIB).into_val(e)
            ),
            event(&f, symbol_short!("complete"), id.into_val(e)),
        ]
    );
    // a: -150 -200 +300 +150 deposit. b: -150 -300 prepay +250 pot +150
    // deposit +100 prepaid refund. c: -150 (whole deposit slashed).
    assert_eq!(f.token.balance(a), 1_100);
    assert_eq!(f.token.balance(b), 1_050);
    assert_eq!(f.token.balance(c), 850);
    assert_eq!(f.token.balance(&f.client.address), 0);
}
