#![cfg(test)]

use crate::errors::Error;
use crate::test_utils::{advance_past_deadline_sized, params, setup, setup_sized};
use crate::types::PenaltyEscalation;

#[test]
fn slash_rate_escalates_and_resets_after_successful_contribution() {
    let f = setup_sized(5, 1_000);
    let a = &f.members[0];
    let b = &f.members[1];
    let circle_params = params(&f.env, &f.token.address, 2);
    let mut circle_params = circle_params;
    circle_params.size = 5;
    let schedule = PenaltyEscalation {
        base_bps: 2_500,
        step_bps: 2_500,
        cap_bps: 7_500,
    };
    let id = f
        .client
        .create_circle_with_escalation(a, &circle_params, &schedule);
    for member in f.members.iter().skip(1) {
        f.client.join(&id, member);
    }

    for member in f.members.iter().filter(|member| *member != b) {
        f.client.contribute(&id, member);
    }
    advance_past_deadline_sized(&f, id);
    f.client.settle_cycle(&id, a);
    assert_eq!(f.client.get_member(&id, b).deposit_remaining, 125);

    for member in f.members.iter().filter(|member| *member != b) {
        f.client.contribute(&id, member);
    }
    advance_past_deadline_sized(&f, id);
    f.client.settle_cycle(&id, a);
    assert_eq!(f.client.get_member(&id, b).deposit_remaining, 75);

    for member in f.members.iter() {
        f.client.contribute(&id, member);
    }
    advance_past_deadline_sized(&f, id);
    f.client.settle_cycle(&id, a);

    for member in f.members.iter().filter(|member| *member != b) {
        f.client.contribute(&id, member);
    }
    advance_past_deadline_sized(&f, id);
    f.client.settle_cycle(&id, a);
    assert_eq!(f.client.get_member(&id, b).deposit_remaining, 50);
}

#[test]
fn invalid_penalty_escalation_is_rejected_before_creation() {
    let f = setup();
    let circle_params = params(&f.env, &f.token.address, 2);
    let schedule = PenaltyEscalation {
        base_bps: 5_000,
        step_bps: 1_000,
        cap_bps: 10_001,
    };
    assert_eq!(
        f.client
            .try_create_circle_with_escalation(&f.members[0], &circle_params, &schedule),
        Err(Ok(Error::BadParams.into()))
    );
    assert_eq!(f.client.total_circles(), 0);
}
