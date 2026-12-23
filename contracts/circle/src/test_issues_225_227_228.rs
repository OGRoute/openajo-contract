#![cfg(test)]
//! Tests for #225 (batched reputation reporting), #227 (post-payout leave
//! lock) and #228 (configurable slash fraction).

extern crate std;

use crate::errors::Error;
use crate::test_utils::{
    advance_past_deadline, create_full_circle, params, setup, Fixture, CONTRIB, DEPOSIT, PERIOD,
};
use crate::types::{CircleParams, CircleStatus};
use crate::MAX_SLASH_BPS;
use soroban_sdk::testutils::{Events, Ledger};
use soroban_sdk::{symbol_short, IntoVal};

/// A full three-member circle with caller-chosen `slash_bps` and `deposit`,
/// created through `create_circle_with_params` (where new circle settings
/// live) and joined by the other two members.
fn circle_with_slash(f: &Fixture, slash_bps: u32, deposit: i128) -> u32 {
    let [a, b, c] = &f.members;
    let id = f.client.create_circle_with_params(
        a,
        &CircleParams {
            deposit,
            slash_bps,
            ..params(&f.env, &f.token.address, 3)
        },
    );
    f.client.join(&id, b);
    f.client.join(&id, c);
    id
}

/// A full three-member circle with a caller-chosen post-payout lock.
fn circle_with_lock(f: &Fixture, post_payout_lock_secs: u64) -> u32 {
    let [a, b, c] = &f.members;
    let id = f.client.create_circle_with_params(
        a,
        &CircleParams {
            post_payout_lock_secs,
            ..params(&f.env, &f.token.address, 3)
        },
    );
    f.client.join(&id, b);
    f.client.join(&id, c);
    id
}

// ── #228 configurable slash fraction ────────────────────────────────────────

#[test]
fn slash_bps_defaults_to_the_full_contribution() {
    let f = setup();
    let id = create_full_circle(&f);
    assert_eq!(
        f.client.get_circle(&id).slash_bps,
        MAX_SLASH_BPS,
        "a circle created without the setting slashes the whole contribution"
    );

    let [a, b, c] = &f.members;
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);

    // c missed: the whole contribution comes out of the deposit and joins
    // the pot, exactly as before #228.
    let st = f.client.get_member(&id, c);
    assert_eq!(st.deposit_remaining, DEPOSIT - CONTRIB);
    assert!(!st.defaulted);
    assert_eq!(f.client.get_circle(&id).slashed_total, CONTRIB);
}

#[test]
fn slash_bps_half_takes_half_the_missed_contribution() {
    let f = setup();
    let id = circle_with_slash(&f, 5_000, DEPOSIT);
    let [a, b, c] = &f.members;
    assert_eq!(f.client.get_circle(&id).slash_bps, 5_000);

    let a_before = f.token.balance(a);
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);

    // 50 % of a 100 contribution is 50, taken from a 150 deposit.
    let st = f.client.get_member(&id, c);
    assert_eq!(st.deposit_remaining, DEPOSIT - CONTRIB / 2);
    assert_eq!(st.misses, 1);
    assert!(!st.defaulted, "the deposit covered the reduced penalty");
    assert_eq!(f.client.get_circle(&id).slashed_total, CONTRIB / 2);

    // The pot is the two contributions plus the smaller slash.
    let pot = CONTRIB * 2 + CONTRIB / 2;
    assert_eq!(f.token.balance(a), a_before - CONTRIB + pot);
}

#[test]
fn slash_bps_zero_takes_nothing_and_never_defaults() {
    let f = setup();
    let id = circle_with_slash(&f, 0, DEPOSIT);
    let [a, b, c] = &f.members;

    let a_before = f.token.balance(a);
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);

    let st = f.client.get_member(&id, c);
    assert_eq!(st.deposit_remaining, DEPOSIT, "no slash at 0 bps");
    assert_eq!(st.misses, 1, "the miss is still counted");
    assert!(!st.defaulted);
    assert_eq!(f.client.get_circle(&id).slashed_total, 0);
    // The pot is the two contributions only.
    assert_eq!(f.token.balance(a), a_before - CONTRIB + CONTRIB * 2);
    // Nothing was reported to reputation: a miss without a slash is not a
    // default.
    assert_eq!(f.rep.get_reputation(c).defaulted, 0);
}

#[test]
fn slash_is_capped_at_the_remaining_deposit_and_then_defaults() {
    let f = setup();
    // 50 % of 100 is 50, but the deposit is only 20: the slash takes what is
    // there and the member defaults because it did not cover the penalty.
    let id = circle_with_slash(&f, 5_000, 20);
    let [a, b, c] = &f.members;

    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);

    let st = f.client.get_member(&id, c);
    assert_eq!(st.deposit_remaining, 0);
    assert!(st.defaulted);
    assert_eq!(f.client.get_circle(&id).slashed_total, 20);
    assert_eq!(f.rep.get_reputation(c).defaulted, 1);
}

#[test]
fn slash_bps_above_the_cap_is_rejected() {
    let f = setup();
    let err = match f.client.try_create_circle_with_params(
        &f.members[0],
        &CircleParams {
            slash_bps: MAX_SLASH_BPS + 1,
            ..params(&f.env, &f.token.address, 3)
        },
    ) {
        Ok(_) => panic!("a circle may not slash more than the contribution"),
        Err(Ok(e)) => e,
        Err(Err(e)) => panic!("unexpected invoke error: {e:?}"),
    };
    assert_eq!(err, Error::BadParams.into());
}

// ── #227 post-payout leave lock ─────────────────────────────────────────────

#[test]
fn recipient_cannot_leave_inside_the_lock_window() {
    let f = setup();
    let lock = 2 * PERIOD;
    let id = circle_with_lock(&f, lock);
    let [a, b, c] = &f.members;
    assert_eq!(f.client.get_circle(&id).post_payout_lock_secs, lock);

    // Cycle 0 pays a, cycle 1 pays b; both settle as soon as everyone has paid.
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, a);
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, a);
    let paid_at = f.env.ledger().timestamp();
    assert!(f.client.get_member(&id, b).received);
    assert_eq!(f.client.get_member(&id, b).received_at, paid_at);

    // One second before the lock expires b is still in.
    f.env
        .ledger()
        .with_mut(|l| l.timestamp = paid_at + lock - 1);
    assert_eq!(
        f.client.try_leave(&id, b),
        Err(Ok(Error::BadStatus.into())),
        "a recipient cannot walk out while the lock holds"
    );
    assert!(!f.client.get_member(&id, b).exited);

    // c, who has not been paid, can never leave an Active circle.
    assert_eq!(f.client.try_leave(&id, c), Err(Ok(Error::BadStatus.into())));
}

#[test]
fn recipient_may_leave_once_the_lock_expires() {
    let f = setup();
    let lock = 2 * PERIOD;
    let id = circle_with_lock(&f, lock);
    let [a, b, c] = &f.members;

    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, a);
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, a);
    let paid_at = f.env.ledger().timestamp();
    let b_before = f.token.balance(b);

    f.env.ledger().with_mut(|l| l.timestamp = paid_at + lock);
    f.client.leave(&id, b);

    // Capture immediately: any view call afterwards replaces the event buffer.
    let events = f.env.events().all().filter_by_contract(&f.client.address);

    // b is out of the rotation with the rest of the deposit returned, and is
    // still listed as a member of the circle, like a `max_misses` exit.
    let st = f.client.get_member(&id, b);
    assert!(st.exited);
    assert!(st.received);
    assert_eq!(st.deposit_remaining, 0);
    assert_eq!(f.token.balance(b), b_before + DEPOSIT);
    assert!(f.client.is_member(&id, b));

    let expected = soroban_sdk::vec![
        &f.env,
        (
            f.client.address.clone(),
            (symbol_short!("circle"), symbol_short!("exited")).into_val(&f.env),
            (id, b.clone(), DEPOSIT).into_val(&f.env),
        ),
    ];
    assert_eq!(events, expected);

    // The circle still finishes: c takes the last pot.
    for m in [a, c] {
        f.client.contribute(&id, m);
    }
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);
    assert!(f.client.get_member(&id, c).received);
}

#[test]
fn zero_lock_lets_a_recipient_leave_at_once() {
    let f = setup();
    let id = circle_with_lock(&f, 0);
    let [a, b, _c] = &f.members;

    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, a);
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, a);
    let b_before = f.token.balance(b);

    // Same ledger timestamp as the payout: with no lock configured, leaving
    // is allowed immediately.
    f.client.leave(&id, b);
    assert!(f.client.get_member(&id, b).exited);
    assert_eq!(f.token.balance(b), b_before + DEPOSIT);
}

#[test]
fn creator_still_cannot_leave_after_being_paid() {
    let f = setup();
    let id = circle_with_lock(&f, 0);
    let [a, _b, _c] = &f.members;

    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, a);
    assert!(f.client.get_member(&id, a).received);

    // a created the circle: `cancel` is the creator's exit and it is only
    // available while the circle is Open.
    assert_eq!(f.client.try_leave(&id, a), Err(Ok(Error::BadStatus.into())));
    assert!(!f.client.get_member(&id, a).exited);
}

#[test]
fn a_forfeited_turn_starts_the_lock_too() {
    let f = setup();
    let lock = 2 * PERIOD;
    let id = circle_with_lock(&f, lock);
    let [a, b, _c] = &f.members;

    // The admin skips cycle 0, which forfeits a's turn without paying them.
    let skipped_at = f.env.ledger().timestamp();
    f.client.force_skip_cycle(&id);
    let st = f.client.get_member(&id, a);
    assert!(st.received, "the turn was consumed");
    assert_eq!(st.received_at, skipped_at);

    // b's turn is untouched, so b cannot leave regardless of the clock.
    assert_eq!(f.client.try_leave(&id, b), Err(Ok(Error::BadStatus.into())));
}

// ── #225 batched reputation reporting ───────────────────────────────────────

#[test]
fn completion_reports_the_whole_circle_in_one_batch() {
    let f = setup();
    let id = create_full_circle(&f);
    let [a, b, c] = &f.members;

    // Three clean cycles: every member is paid and the circle completes.
    for _ in 0..3 {
        for m in f.members.iter() {
            f.client.contribute(&id, m);
        }
        f.client.settle_cycle(&id, a);
    }
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);

    for m in [a, b, c] {
        let rep = f.rep.get_reputation(m);
        assert_eq!(rep.completed, 1, "every member is reported exactly once");
        assert_eq!(rep.defaulted, 0);
        // #226: the batch writes history as well as the counters.
        let history = f.rep.get_history(m, &0, &100);
        assert_eq!(history.len(), 1);
        assert_eq!(history.get_unchecked(0).context, id as u64);
    }
}

#[test]
fn several_defaults_in_one_cycle_are_all_reported() {
    let f = setup();
    // A deposit smaller than the contribution: a single miss defaults.
    let id = circle_with_slash(&f, MAX_SLASH_BPS, 20);
    let [a, b, c] = &f.members;

    // Only a pays, so b and c both default in the same settlement.
    f.client.contribute(&id, a);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);

    for m in [b, c] {
        let rep = f.rep.get_reputation(m);
        assert_eq!(rep.defaulted, 1, "each default is recorded once");
        assert_eq!(rep.completed, 0);
        assert_eq!(f.rep.get_history_len(m), 1);
    }
    // a was paid and was the only member left, so the circle completed and a
    // is reported through the single-member path.
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Completed);
    assert_eq!(f.rep.get_reputation(a).completed, 1);
}

#[test]
fn a_single_default_still_goes_through_the_single_entry_point() {
    let f = setup();
    let id = circle_with_slash(&f, MAX_SLASH_BPS, 20);
    let [a, b, c] = &f.members;

    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);

    assert_eq!(f.rep.get_reputation(c).defaulted, 1);
    assert_eq!(f.rep.get_reputation(b).defaulted, 0);
    let history = f.rep.get_history(c, &0, &100);
    assert_eq!(history.len(), 1);
    assert_eq!(history.get_unchecked(0).context, id as u64);
}

#[test]
fn settlement_without_outcomes_reports_nothing() {
    let f = setup();
    let id = create_full_circle(&f);
    let [a, b, c] = &f.members;

    // One clean cycle: a is paid, nobody defaults and the circle is not done,
    // so there is nothing to report at all.
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, a);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Active);

    for m in [a, b, c] {
        assert_eq!(f.rep.get_history_len(m), 0);
        assert_eq!(f.rep.get_reputation(m).completed, 0);
        assert_eq!(f.rep.get_reputation(m).defaulted, 0);
    }
}
