#![cfg(test)]

extern crate std;

use crate::{
    errors::Error,
    test_utils::{params, setup, CONTRIB, DEPOSIT, PERIOD},
    CircleStatus,
};
use soroban_sdk::{testutils::Address as _, Address, Bytes, BytesN};

#[test]
fn get_member_contributed_reports_current_cycle_and_handles_unknown_ids() {
    use soroban_sdk::testutils::storage::Persistent as _;

    let f = setup();
    let [a, b, c] = &f.members;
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
        &0,
    );
    f.client.join(&id, b);
    f.client.join(&id, c);
    f.client.contribute(&id, a);

    let paid_key = crate::storage::DataKey::Paid(id, 0, a.clone());
    let ttl_before = f.env.as_contract(&f.client.address, || {
        f.env.storage().persistent().get_ttl(&paid_key)
    });
    assert!(f.client.get_member_contributed(&id, a));
    let ttl_after = f.env.as_contract(&f.client.address, || {
        f.env.storage().persistent().get_ttl(&paid_key)
    });
    assert_eq!(ttl_after, ttl_before);
    assert!(!f.client.get_member_contributed(&id, b));
    assert!(!f
        .client
        .get_member_contributed(&id, &Address::generate(&f.env)));
    assert!(!f.client.get_member_contributed(&(id + 1), a));

    f.client.contribute(&id, b);
    f.client.contribute(&id, c);
    f.client.settle_cycle(&id, a);
    assert!(!f.client.get_member_contributed(&id, a));
}

#[test]
fn get_payout_order_returns_join_order_while_open_and_active() {
    let f = setup();
    let [a, b, c] = &f.members;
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
        &0,
    );
    f.client.join(&id, b);
    assert_eq!(
        f.client.get_payout_order(&id),
        soroban_sdk::vec![&f.env, a.clone(), b.clone()]
    );
    f.client.join(&id, c);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Active);
    assert_eq!(
        f.client.get_payout_order(&id),
        soroban_sdk::vec![&f.env, a.clone(), b.clone(), c.clone()]
    );
    let custom_order = soroban_sdk::vec![&f.env, c.clone(), b.clone(), a.clone()];
    f.client.set_payout_order(&id, a, &custom_order);
    assert_eq!(f.client.get_payout_order(&id), custom_order);
    assert_eq!(f.client.get_payout_order(&(id + 1)).len(), 0);
}

#[test]
fn get_payout_order_exposes_randomized_order_after_activation() {
    let f = setup();
    let [a, b, c] = &f.members;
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
        &true,
        &0,
    );
    f.client.join(&id, b);
    f.client.join(&id, c);

    let payout_order = f.client.get_payout_order(&id);
    assert_eq!(payout_order, f.client.get_members(&id));
    assert_eq!(payout_order.len(), 3);
    for member in [a, b, c] {
        assert!(payout_order.contains(member));
    }
}

#[test]
fn circle_metadata_is_created_updated_and_length_limited() {
    let f = setup();
    let creator = &f.members[0];
    let mut circle_params = params(&f.env, &f.token.address, 3);
    circle_params.name = Bytes::from_slice(&f.env, &[b'n'; 64]);
    circle_params.description = Some(Bytes::from_slice(&f.env, &[b'd'; 256]));
    let id = f.client.create_circle_with_params(creator, &circle_params);

    let circle = f.client.get_circle(&id);
    assert_eq!(circle.name, circle_params.name);
    assert_eq!(circle.description, circle_params.description);

    let updated_name = Bytes::from_slice(&f.env, b"Updated circle");
    let updated_description = Some(Bytes::from_slice(&f.env, b"Updated description"));
    f.client
        .update_circle_metadata(&id, creator, &updated_name, &updated_description);
    let circle = f.client.get_circle(&id);
    assert_eq!(circle.name, updated_name);
    assert_eq!(circle.description, updated_description);

    let too_long_name = Bytes::from_slice(&f.env, &[b'n'; 65]);
    circle_params.name = too_long_name;
    assert_eq!(
        f.client
            .try_create_circle_with_params(creator, &circle_params),
        Err(Ok(Error::BadParams.into()))
    );

    let too_long_description = Some(Bytes::from_slice(&f.env, &[b'd'; 257]));
    assert_eq!(
        f.client
            .try_update_circle_metadata(&id, creator, &updated_name, &too_long_description,),
        Err(Ok(Error::BadParams.into()))
    );
    assert_eq!(f.client.get_circle(&id).name, updated_name);

    let invalid_utf8 = Bytes::from_slice(&f.env, &[0xff]);
    assert_eq!(
        f.client
            .try_update_circle_metadata(&id, creator, &invalid_utf8, &None),
        Err(Ok(Error::BadParams.into()))
    );

    f.client.join(&id, &f.members[1]);
    f.client.join(&id, &f.members[2]);
    assert_eq!(f.client.get_circle(&id).status, CircleStatus::Active);
    assert_eq!(
        f.client
            .try_update_circle_metadata(&id, creator, &updated_name, &updated_description),
        Err(Ok(Error::BadStatus.into()))
    );
}

#[test]
fn invite_only_circle_accepts_valid_code_and_rejects_missing_or_wrong_code() {
    let f = setup();
    let [creator, joiner, _] = &f.members;
    let mut circle_params = params(&f.env, &f.token.address, 2);
    circle_params.invite_only = true;
    let id = f.client.create_circle_with_params(creator, &circle_params);
    let code = BytesN::from_array(&f.env, &[9; 32]);
    let rotated_code = BytesN::from_array(&f.env, &[8; 32]);
    let code_hash = f.env.crypto().sha256(&code.to_bytes()).to_bytes();
    let rotated_hash = f.env.crypto().sha256(&rotated_code.to_bytes()).to_bytes();

    f.client.set_invite_code(&id, creator, &code_hash);
    f.client.set_invite_code(&id, creator, &rotated_hash);
    assert_eq!(
        f.client.try_join_circle(&id, joiner, &Some(code.clone())),
        Err(Ok(Error::Unauthorized.into()))
    );
    assert_eq!(
        f.client.try_join_circle(&id, joiner, &None),
        Err(Ok(Error::Unauthorized.into()))
    );
    assert_eq!(
        f.client.try_join(&id, joiner),
        Err(Ok(Error::Unauthorized.into()))
    );

    f.client.join_circle(&id, joiner, &Some(rotated_code));
    assert!(f.client.is_member(&id, joiner));
}

#[test]
fn non_invite_circle_ignores_supplied_invite_code() {
    let f = setup();
    let [creator, joiner, _] = &f.members;
    let circle_params = params(&f.env, &f.token.address, 2);
    let id = f.client.create_circle_with_params(creator, &circle_params);
    let irrelevant_code = Some(BytesN::from_array(&f.env, &[1; 32]));

    f.client.join_circle(&id, joiner, &irrelevant_code);
    assert!(f.client.is_member(&id, joiner));
}
