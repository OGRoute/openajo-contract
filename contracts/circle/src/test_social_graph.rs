#![cfg(test)]

use crate::test_utils::{create_full_circle, setup};

#[test]
fn joining_members_are_recorded_as_co_members() {
    let f = setup();
    let id = create_full_circle(&f);
    let [alice, bob, carol] = &f.members;

    assert_eq!(
        f.rep.get_co_members(alice),
        soroban_sdk::vec![&f.env, bob.clone(), carol.clone()]
    );
    assert_eq!(
        f.rep.get_co_members(bob),
        soroban_sdk::vec![&f.env, alice.clone(), carol.clone()]
    );
    assert_eq!(f.rep.shared_circles(alice, bob), 1);
    assert_eq!(f.rep.shared_circles(bob, carol), 1);
    assert_eq!(f.client.get_members(&id).len(), 3);
}
