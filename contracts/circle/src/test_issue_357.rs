#![cfg(test)]

use crate::test_utils::{params, setup};
use crate::types::PayoutSchedule;

#[test]
fn named_payout_schedules_resolve_to_seconds() {
    let f = setup();
    let creator = &f.members[0];
    let schedules = [
        (PayoutSchedule::Weekly, 604_800),
        (PayoutSchedule::Biweekly, 1_209_600),
        (PayoutSchedule::Monthly, 2_592_000),
        (PayoutSchedule::Custom(7_200), 7_200),
    ];

    for (schedule, expected_period) in schedules {
        let circle_params = params(&f.env, &f.token.address, 2);
        let id = f
            .client
            .create_circle_with_schedule(creator, &circle_params, &schedule);
        assert_eq!(f.client.get_circle(&id).period_secs, expected_period);
    }
}

#[test]
fn custom_schedule_still_uses_period_validation() {
    let f = setup();
    let circle_params = params(&f.env, &f.token.address, 2);
    assert!(f
        .client
        .try_create_circle_with_schedule(
            &f.members[0],
            &circle_params,
            &PayoutSchedule::Custom(3_599),
        )
        .is_err());
}
