#![cfg(test)]

use crate::errors::Error;
use crate::test_utils::{params, setup};
use soroban_sdk::Bytes;

#[test]
fn templates_support_crud_and_circle_creation() {
    let f = setup();
    let [creator, _b, _c] = &f.members;
    let name = Bytes::from_slice(&f.env, b"Weekly two-member circle");
    let template_params = params(&f.env, &f.token.address, 2);

    let id = f.client.create_template(&name, &template_params);
    assert_eq!(id, 0);
    let stored = f.client.get_template(&id);
    assert_eq!(stored.name, name);
    assert_eq!(stored.params.contribution, 100);

    let updated_name = Bytes::from_slice(&f.env, b"Updated weekly circle");
    let mut updated_params = template_params.clone();
    updated_params.contribution = 250;
    f.client
        .update_template(&id, &updated_name, &updated_params);

    let templates = f.client.get_templates(&0, &10);
    assert_eq!(templates.len(), 1);
    assert_eq!(templates.get(0).unwrap().1.name, updated_name);

    let circle_id = f.client.create_circle_from_template(creator, &id);
    let circle = f.client.get_circle(&circle_id);
    assert_eq!(circle.contribution, 250);
    assert_eq!(circle.period_secs, template_params.period_secs);
    assert_eq!(circle.token, f.token.address);

    f.client.delete_template(&id);
    assert_eq!(f.client.total_templates(), 1);
    assert!(f.client.get_templates(&0, &10).is_empty());
    assert_eq!(
        f.client.try_get_template(&id),
        Err(Ok(Error::NotFound.into()))
    );
}

#[test]
fn invalid_template_is_rejected_without_consuming_an_id() {
    let f = setup();
    let empty_name = Bytes::new(&f.env);
    let template_params = params(&f.env, &f.token.address, 2);

    assert_eq!(
        f.client.try_create_template(&empty_name, &template_params),
        Err(Ok(Error::BadParams.into()))
    );
    assert_eq!(f.client.total_templates(), 0);
}
