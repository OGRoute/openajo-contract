#![cfg(test)]

extern crate std;

use crate::test_utils::{
    advance_past_deadline, create_full_circle, setup, CONTRIB, DEPOSIT, PERIOD,
};
use soroban_sdk::BytesN;

// ---- get_unpaid ------------------------------------------------------------

#[test]
fn get_unpaid_returns_all_members_before_any_payment() {
    let f = setup();
    let id = create_full_circle(&f);
    let unpaid = f.client.get_unpaid(&id);
    assert_eq!(unpaid.len(), 3);
    for m in f.members.iter() {
        assert!(unpaid.contains(m));
    }
}

#[test]
fn get_unpaid_excludes_members_who_paid() {
    let f = setup();
    let [a, b, c] = &f.members;
    let id = create_full_circle(&f);
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    let unpaid = f.client.get_unpaid(&id);
    assert_eq!(unpaid.len(), 1);
    assert!(unpaid.contains(c));
    assert!(!unpaid.contains(a));
    assert!(!unpaid.contains(b));
}

#[test]
fn get_unpaid_empty_when_all_paid() {
    let f = setup();
    let id = create_full_circle(&f);
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    assert_eq!(f.client.get_unpaid(&id).len(), 0);
}

#[test]
fn get_unpaid_excludes_defaulted_members() {
    let f = setup();
    let [a, b, c] = &f.members;
    let id = create_full_circle(&f);
    // Default c over two missed cycles (deposit 150: slashed 100 in cycle 0,
    // then 50 in cycle 1 which exhausts the deposit and marks a default).
    for _ in 0..2 {
        f.client.contribute(&id, a);
        f.client.contribute(&id, b);
        advance_past_deadline(&f, id);
        f.client.settle_cycle(&id, &f.members[0]);
    }
    assert!(f.client.get_member(&id, c).defaulted);
    // c is defaulted: it must not appear in the unpaid list for cycle 2.
    let unpaid = f.client.get_unpaid(&id);
    assert!(!unpaid.contains(c));
    // a and b have not yet paid cycle 2 and are not defaulted.
    assert!(unpaid.contains(a));
    assert!(unpaid.contains(b));
}

// ---- next_recipient --------------------------------------------------------

#[test]
fn next_recipient_is_first_member_before_any_payout() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    let id = create_full_circle(&f);
    assert_eq!(f.client.next_recipient(&id), Some(a.clone()));
}

#[test]
fn next_recipient_advances_in_join_order() {
    let f = setup();
    let [_a, b, c] = &f.members;
    let id = create_full_circle(&f);
    // Settle cycle 0: a receives.
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, &f.members[0]);
    assert_eq!(f.client.next_recipient(&id), Some(b.clone()));
    // Settle cycle 1: b receives.
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    f.client.settle_cycle(&id, &f.members[0]);
    assert_eq!(f.client.next_recipient(&id), Some(c.clone()));
}

#[test]
fn next_recipient_skips_defaulted_members() {
    let f = setup();
    let [a, b, c] = &f.members;
    // Zero-deposit circle: a single missed payment defaults the member immediately.
    let id = f
        .client
        .create_circle(a, &f.token.address, &CONTRIB, &0, &3, &PERIOD, &None::<BytesN<32>>, &0u64, &false, &false, &0u32);
    f.client.join(&id, b);
    f.client.join(&id, c);
    // Cycle 0: a and c pay; b misses and defaults at once (deposit = 0).
    f.client.contribute(&id, a);
    f.client.contribute(&id, c);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, &f.members[0]);
    // a received the pot; b defaulted without receiving.
    assert!(f.client.get_member(&id, a).received);
    assert!(f.client.get_member(&id, b).defaulted);
    assert!(!f.client.get_member(&id, b).received);
    // next_recipient must skip b and return c.
    assert_eq!(f.client.next_recipient(&id), Some(c.clone()));
}

#[test]
fn next_recipient_is_none_when_all_active_members_received() {
    let f = setup();
    let id = create_full_circle(&f);
    for _ in 0..3 {
        for m in f.members.iter() {
            f.client.contribute(&id, m);
        }
        f.client.settle_cycle(&id, &f.members[0]);
    }
    // Circle completed; every member has received.
    assert_eq!(f.client.next_recipient(&id), None);
}

// ---- is_due ----------------------------------------------------------------

#[test]
fn is_due_false_before_deadline_with_unpaid_member() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let id = create_full_circle(&f);
    // a and b have paid; c has not — not yet due.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    assert!(!f.client.is_due(&id));
}

#[test]
fn is_due_true_when_all_active_members_have_paid() {
    let f = setup();
    let id = create_full_circle(&f);
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    assert!(f.client.is_due(&id));
}

#[test]
fn is_due_true_after_deadline_even_with_unpaid_members() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let id = create_full_circle(&f);
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    assert!(f.client.is_due(&id));
}

#[test]
fn is_due_false_for_open_circle() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    let id = f
        .client
        .create_circle(a, &f.token.address, &CONTRIB, &DEPOSIT, &3, &PERIOD, &None::<BytesN<32>>, &0u64, &false, &false, &0u32);
    assert!(!f.client.is_due(&id));
}

#[test]
fn is_due_false_for_completed_circle() {
    let f = setup();
    let id = create_full_circle(&f);
    for _ in 0..3 {
        for m in f.members.iter() {
            f.client.contribute(&id, m);
        }
        f.client.settle_cycle(&id, &f.members[0]);
    }
    // Well past the last deadline, but Completed is not Active.
    advance_past_deadline(&f, id);
    assert!(!f.client.is_due(&id));
}

#[test]
fn is_due_ignores_defaulted_members_when_all_active_paid() {
    let f = setup();
    let [a, b, c] = &f.members;
    // Deposit 50 < contribution, so c defaults on its first miss while the
    // circle still has b left to pay.
    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &50,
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
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, &f.members[0]);
    assert!(f.client.get_member(&id, c).defaulted);
    // Cycle 1: only a and b are active. Both pay → due before the deadline.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    assert!(f.client.is_due(&id));
}

// ---- pot_preview -----------------------------------------------------------

#[test]
fn pot_preview_full_payment_equals_size_times_contribution() {
    let f = setup();
    let id = create_full_circle(&f);
    for m in f.members.iter() {
        f.client.contribute(&id, m);
    }
    // 3 × 100 = 300.
    assert_eq!(f.client.pot_preview(&id), 3 * CONTRIB);
}

#[test]
fn pot_preview_includes_deposit_slashes_for_unpaid_members() {
    let f = setup();
    let [a, b, _c] = &f.members;
    let id = create_full_circle(&f);
    // a and b pay; c does not. If settled now, c's slash = min(150, 100) = 100.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    // pot = 100 (a) + 100 (b) + 100 (c slash) = 300.
    assert_eq!(f.client.pot_preview(&id), 3 * CONTRIB);
}

#[test]
fn pot_preview_caps_slash_at_deposit_when_deposit_is_less_than_contribution() {
    let f = setup();
    let [a, b, c] = &f.members;
    // Zero-deposit circle: an unpaid member contributes 0 to the pot.
    let id = f
        .client
        .create_circle(a, &f.token.address, &CONTRIB, &0, &3, &PERIOD, &None::<BytesN<32>>, &0u64, &false, &false, &0u32);
    f.client.join(&id, b);
    f.client.join(&id, c);
    // Only a and b pay; c's slash = min(0, 100) = 0.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    // pot = 100 + 100 + 0 = 200.
    assert_eq!(f.client.pot_preview(&id), 2 * CONTRIB);
}

#[test]
fn pot_preview_partial_deposit_slash() {
    // After c misses one cycle (deposit 150 → 50), pot_preview for cycle 1
    // should use the remaining 50 as c's slash (50 < 100).
    let f = setup();
    let [a, b, c] = &f.members;
    let id = create_full_circle(&f);
    // Cycle 0: a and b pay; c misses. Deadline triggers; c loses 100.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, &f.members[0]);
    assert_eq!(
        f.client.get_member(&id, c).deposit_remaining,
        DEPOSIT - CONTRIB
    );
    // Cycle 1: nobody has paid yet; c's remaining deposit is 50.
    // pot_preview = min(150, 100) [a] + min(150, 100) [b] + min(50, 100) [c]
    //             = 100 + 100 + 50 = 250.
    assert_eq!(f.client.pot_preview(&id), 2 * CONTRIB + (DEPOSIT - CONTRIB));
}

#[test]
fn pot_preview_excludes_defaulted_members() {
    let f = setup();
    let [a, b, c] = &f.members;
    // Deposit 50 < contribution, so c defaults on its first miss while the
    // circle still has b left to pay.
    let id = f.client.create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &50,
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
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, &f.members[0]);
    assert!(f.client.get_member(&id, c).defaulted);
    // Cycle 1: neither a nor b has paid yet; c is excluded.
    // pot_preview = min(50, 100) [a] + min(50, 100) [b] = 100.
    assert_eq!(f.client.pot_preview(&id), 100);
}

#[test]
fn pot_preview_zero_when_no_active_members_remain() {
    // Edge: all members defaulted → pot is zero (no one contributes or slashes).
    let f = setup();
    let [a, b, c] = &f.members;
    // Use a zero-deposit circle so every miss is an immediate default.
    let id = f
        .client
        .create_circle(a, &f.token.address, &CONTRIB, &0, &3, &PERIOD, &None::<BytesN<32>>, &0u64, &false, &false, &0u32);
    f.client.join(&id, b);
    f.client.join(&id, c);
    // Cycle 0: nobody pays. All three default at the deadline.
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, &f.members[0]);
    // All defaulted; contract holds nothing.
    assert!(f.client.get_member(&id, a).defaulted);
    assert!(f.client.get_member(&id, b).defaulted);
    assert!(f.client.get_member(&id, c).defaulted);
    // pot_preview on the now-completed circle returns 0.
    assert_eq!(f.client.pot_preview(&id), 0);
}

// ---- get_member_stats (#273) -----------------------------------------------

#[test]
fn member_stats_zero_before_any_circle() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    let stats = f.client.get_member_stats(a);
    assert_eq!(stats.circles_joined, 0);
    assert_eq!(stats.circles_completed, 0);
    assert_eq!(stats.circles_defaulted, 0);
}

#[test]
fn member_stats_joined_increments_on_create_and_join() {
    let f = setup();
    let [a, b, c] = &f.members;
    // a creates (and joins) the circle; b and c join explicitly.
    let _id = create_full_circle(&f);
    assert_eq!(f.client.get_member_stats(a).circles_joined, 1);
    assert_eq!(f.client.get_member_stats(b).circles_joined, 1);
    assert_eq!(f.client.get_member_stats(c).circles_joined, 1);
}

#[test]
fn member_stats_completed_increments_when_circle_completes() {
    use crate::test_utils::{setup_sized, advance_past_deadline_sized};
    // 2-member circle completes in 2 cycles.
    let f = setup_sized(2, 1_000);
    let a = &f.members[0];
    let b = &f.members[1];
    let id = f.client.create_circle(
        a, &f.token.address, &100, &150, &2, &PERIOD,
        &None::<BytesN<32>>, &0u64, &false, &false, &0u32,
    );
    f.client.join(&id, b);
    // Cycle 0: both contribute.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline_sized(&f, id);
    f.client.settle_cycle(&id, a);
    // Cycle 1: both contribute.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline_sized(&f, id);
    f.client.settle_cycle(&id, a);
    // Circle should now be Completed.
    assert_eq!(f.client.get_member_stats(a).circles_completed, 1);
    assert_eq!(f.client.get_member_stats(a).circles_defaulted, 0);
    assert_eq!(f.client.get_member_stats(b).circles_completed, 1);
    assert_eq!(f.client.get_member_stats(b).circles_defaulted, 0);
}

#[test]
fn member_stats_defaulted_increments_when_member_defaults() {
    // Use a zero-deposit circle so the first miss is an instant default.
    let f = setup();
    let [a, b, c] = &f.members;
    let id = f.client.create_circle(
        a, &f.token.address, &CONTRIB, &0, &3, &PERIOD,
        &None::<BytesN<32>>, &0u64, &false, &false, &0u32,
    );
    f.client.join(&id, b);
    f.client.join(&id, c);
    // Only a contributes; b and c miss and default at the deadline.
    f.client.contribute(&id, a);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);
    assert_eq!(f.client.get_member_stats(b).circles_defaulted, 1);
    assert_eq!(f.client.get_member_stats(c).circles_defaulted, 1);
    assert_eq!(f.client.get_member_stats(a).circles_defaulted, 0);
}

#[test]
fn member_stats_accumulate_across_multiple_circles() {
    use crate::test_utils::{setup_sized, advance_past_deadline_sized};
    // Both members join 3 separate 2-member circles and complete them all.
    let f = setup_sized(2, 10_000);
    let a = &f.members[0];
    let b = &f.members[1];
    for _ in 0..3 {
        let id = f.client.create_circle(
            a, &f.token.address, &100, &150, &2, &PERIOD,
            &None::<BytesN<32>>, &0u64, &false, &false, &0u32,
        );
        f.client.join(&id, b);
        for _ in 0..2 {
            f.client.contribute(&id, a);
            f.client.contribute(&id, b);
            advance_past_deadline_sized(&f, id);
            f.client.settle_cycle(&id, a);
        }
    }
    let stats_a = f.client.get_member_stats(a);
    assert_eq!(stats_a.circles_joined, 3);
    assert_eq!(stats_a.circles_completed, 3);
    assert_eq!(stats_a.circles_defaulted, 0);
    let stats_b = f.client.get_member_stats(b);
    assert_eq!(stats_b.circles_joined, 3);
    assert_eq!(stats_b.circles_completed, 3);
    assert_eq!(stats_b.circles_defaulted, 0);
}

// ---- randomize_order distribution (#271) ------------------------------------

#[test]
fn randomize_order_covers_all_positions() {
    // Activate the same 3-member circle 30 times (each in a fresh env so the
    // PRNG gets a different seed each run). Every position (0, 1, 2) must
    // appear at least once in slot 0, proving the shuffle is not biased toward
    // the creator always landing first.
    use crate::test_utils::setup_sized;
    let mut pos0_seen = [false; 3];
    for _trial in 0..30 {
        let f = setup_sized(3, 1_000);
        let a = f.members[0].clone();
        let b = f.members[1].clone();
        let c = f.members[2].clone();
        let id = f.client.create_circle(
            &a, &f.token.address, &100, &150, &3, &PERIOD,
            &None::<BytesN<32>>, &0u64, &false, &true, &0u32,
        );
        f.client.join(&id, &b);
        f.client.join(&id, &c); // last join triggers shuffle
        let shuffled = f.client.get_members(&id);
        let first = shuffled.get(0).unwrap();
        for (i, orig) in [&a, &b, &c].iter().enumerate() {
            if first == **orig {
                pos0_seen[i] = true;
            }
        }
    }
    // All three members must have appeared in position 0 at least once.
    assert!(
        pos0_seen[0] && pos0_seen[1] && pos0_seen[2],
        "randomize_order appears biased: pos0_seen={pos0_seen:?}",
    );
}
}

// ---- get_member_stats (#273) -----------------------------------------------

#[test]
fn member_stats_zero_before_any_circle() {
    let f = setup();
    let [a, _b, _c] = &f.members;
    let stats = f.client.get_member_stats(a);
    assert_eq!(stats.circles_joined, 0);
    assert_eq!(stats.circles_completed, 0);
    assert_eq!(stats.circles_defaulted, 0);
}

#[test]
fn member_stats_joined_increments_on_create_and_join() {
    let f = setup();
    let [a, b, c] = &f.members;
    // a creates (and joins) the circle; b and c join explicitly.
    let _id = create_full_circle(&f);
    assert_eq!(f.client.get_member_stats(a).circles_joined, 1);
    assert_eq!(f.client.get_member_stats(b).circles_joined, 1);
    assert_eq!(f.client.get_member_stats(c).circles_joined, 1);
}

#[test]
fn member_stats_completed_increments_when_circle_completes() {
    use crate::test_utils::{setup_sized, advance_past_deadline_sized};
    // 2-member circle completes in 2 cycles.
    let f = setup_sized(2, 1_000);
    let a = &f.members[0];
    let b = &f.members[1];
    let id = f.client.create_circle(
        a, &f.token.address, &100, &150, &2, &PERIOD,
        &None::<BytesN<32>>, &0u64, &false, &false, &0u32,
    );
    f.client.join(&id, b);
    // Cycle 0: both contribute.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline_sized(&f, id);
    f.client.settle_cycle(&id, a);
    // Cycle 1: both contribute.
    f.client.contribute(&id, a);
    f.client.contribute(&id, b);
    advance_past_deadline_sized(&f, id);
    f.client.settle_cycle(&id, a);
    // Circle should now be Completed.
    assert_eq!(f.client.get_member_stats(a).circles_completed, 1);
    assert_eq!(f.client.get_member_stats(a).circles_defaulted, 0);
    assert_eq!(f.client.get_member_stats(b).circles_completed, 1);
    assert_eq!(f.client.get_member_stats(b).circles_defaulted, 0);
}

#[test]
fn member_stats_defaulted_increments_when_member_defaults() {
    // Use a zero-deposit circle so the first miss is an instant default.
    let f = setup();
    let [a, b, c] = &f.members;
    let id = f.client.create_circle(
        a, &f.token.address, &CONTRIB, &0, &3, &PERIOD,
        &None::<BytesN<32>>, &0u64, &false, &false, &0u32,
    );
    f.client.join(&id, b);
    f.client.join(&id, c);
    // Only a contributes; b and c miss and default at the deadline.
    f.client.contribute(&id, a);
    advance_past_deadline(&f, id);
    f.client.settle_cycle(&id, a);
    assert_eq!(f.client.get_member_stats(b).circles_defaulted, 1);
    assert_eq!(f.client.get_member_stats(c).circles_defaulted, 1);
    assert_eq!(f.client.get_member_stats(a).circles_defaulted, 0);
}

#[test]
fn member_stats_accumulate_across_multiple_circles() {
    use crate::test_utils::{setup_sized, advance_past_deadline_sized};
    // Both members join 3 separate 2-member circles and complete them all.
    let f = setup_sized(2, 10_000);
    let a = &f.members[0];
    let b = &f.members[1];
    for _ in 0..3 {
        let id = f.client.create_circle(
            a, &f.token.address, &100, &150, &2, &PERIOD,
            &None::<BytesN<32>>, &0u64, &false, &false, &0u32,
        );
        f.client.join(&id, b);
        for _ in 0..2 {
            f.client.contribute(&id, a);
            f.client.contribute(&id, b);
            advance_past_deadline_sized(&f, id);
            f.client.settle_cycle(&id, a);
        }
    }
    let stats_a = f.client.get_member_stats(a);
    assert_eq!(stats_a.circles_joined, 3);
    assert_eq!(stats_a.circles_completed, 3);
    assert_eq!(stats_a.circles_defaulted, 0);
    let stats_b = f.client.get_member_stats(b);
    assert_eq!(stats_b.circles_joined, 3);
    assert_eq!(stats_b.circles_completed, 3);
    assert_eq!(stats_b.circles_defaulted, 0);
}

// ---- randomize_order distribution (#271) ------------------------------------

#[test]
fn randomize_order_covers_all_positions() {
    // Activate the same 3-member circle 30 times (each in a fresh env so the
    // PRNG gets a different seed each run). Every position (0, 1, 2) must
    // appear at least once in slot 0, proving the shuffle is not biased toward
    // the creator always landing first.
    use crate::test_utils::setup_sized;
    let mut pos0_seen = [false; 3];
    for _trial in 0..30 {
        let f = setup_sized(3, 1_000);
        let a = f.members[0].clone();
        let b = f.members[1].clone();
        let c = f.members[2].clone();
        let id = f.client.create_circle(
            &a, &f.token.address, &100, &150, &3, &PERIOD,
            &None::<BytesN<32>>, &0u64, &false, &true, &0u32,
        );
        f.client.join(&id, &b);
        f.client.join(&id, &c); // last join triggers shuffle
        let shuffled = f.client.get_members(&id);
        let first = shuffled.get(0).unwrap();
        for (i, orig) in [&a, &b, &c].iter().enumerate() {
            if first == **orig {
                pos0_seen[i] = true;
            }
        }
    }
    // All three members must have appeared in position 0 at least once.
    assert!(
        pos0_seen[0] && pos0_seen[1] && pos0_seen[2],
        "randomize_order appears biased: pos0_seen={pos0_seen:?}",
    );
}
