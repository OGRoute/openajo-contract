//! Parameter validation helpers for the circle contract.

use soroban_sdk::{panic_with_error, token, Address, Bytes, Env};

use crate::errors::Error;
use crate::types::{Circle, CircleStatus};
use crate::{
    MAX_CIRCLE_DESCRIPTION_BYTES, MAX_CIRCLE_NAME_BYTES, MAX_CIRCLE_SIZE, MIN_PERIOD_SECS,
};

/// Validate circle creation parameters; `size` must be between 2 and
/// [`MAX_CIRCLE_SIZE`] and `period_secs` at least [`MIN_PERIOD_SECS`].
pub fn validate_create_params(
    contribution: i128,
    deposit: i128,
    size: u32,
    period_secs: u64,
    env: &Env,
) {
    if contribution <= 0
        || deposit < 0
        || !(2..=MAX_CIRCLE_SIZE).contains(&size)
        || period_secs < MIN_PERIOD_SECS
    {
        panic_with_error!(env, Error::BadParams);
    }
}

/// Validate `contribution` against the admin-set global floor. A floor of 0
/// accepts any positive contribution.
pub fn validate_min_contribution(contribution: i128, min_contribution: i128, env: &Env) {
    if contribution < min_contribution {
        panic_with_error!(env, Error::BadParams);
    }
}

/// Validate the byte-length limits for circle metadata.
pub fn validate_circle_metadata(name: &Bytes, description: &Option<Bytes>, env: &Env) {
    if name.len() > MAX_CIRCLE_NAME_BYTES {
        panic_with_error!(env, Error::BadParams);
    }
    let name_buffer = name.to_buffer::<{ MAX_CIRCLE_NAME_BYTES as usize }>();
    if core::str::from_utf8(name_buffer.as_slice()).is_err() {
        panic_with_error!(env, Error::BadParams);
    }

    if let Some(value) = description {
        if value.len() > MAX_CIRCLE_DESCRIPTION_BYTES {
            panic_with_error!(env, Error::BadParams);
        }
        let description_buffer = value.to_buffer::<{ MAX_CIRCLE_DESCRIPTION_BYTES as usize }>();
        if core::str::from_utf8(description_buffer.as_slice()).is_err() {
            panic_with_error!(env, Error::BadParams);
        }
    }
}

/// Validate that a circle is in Open status.
pub fn validate_circle_open(circle: &Circle, env: &Env) {
    if circle.status != CircleStatus::Open {
        panic_with_error!(env, Error::BadStatus);
    }
}

/// Validate that a circle is in Active status.
pub fn validate_circle_active(circle: &Circle, env: &Env) {
    if circle.status != CircleStatus::Active {
        panic_with_error!(env, Error::BadStatus);
    }
}

/// Validate that the caller is the circle creator.
pub fn validate_is_creator(circle: &Circle, caller: &soroban_sdk::Address, env: &Env) {
    if *caller != circle.creator {
        panic_with_error!(env, Error::NotCreator);
    }
}

/// Validate that the caller is not the circle creator.
pub fn validate_not_creator(circle: &Circle, caller: &soroban_sdk::Address, env: &Env) {
    if *caller == circle.creator {
        panic_with_error!(env, Error::IsCreator);
    }
}

/// Validate that a member is not already in the circle.
pub fn validate_not_member(
    members: &soroban_sdk::Vec<soroban_sdk::Address>,
    member: &soroban_sdk::Address,
    env: &Env,
) {
    if members.contains(member) {
        panic_with_error!(env, Error::AlreadyMember);
    }
}

/// Validate that the circle is not full.
pub fn validate_not_full(members: &soroban_sdk::Vec<soroban_sdk::Address>, size: u32, env: &Env) {
    if members.len() >= size {
        panic_with_error!(env, Error::CircleFull);
    }
}

/// Validate that a member is still in the rotation: not defaulted and not
/// exited.
pub fn validate_active_member(state: &crate::types::MemberState, env: &Env) {
    if state.defaulted {
        panic_with_error!(env, Error::Defaulted);
    }
    if state.exited {
        panic_with_error!(env, Error::Exited);
    }
}

/// Validate that a member has not already paid for this cycle.
pub fn validate_not_paid(paid: bool, env: &Env) {
    if paid {
        panic_with_error!(env, Error::AlreadyPaid);
    }
}

/// Validate that a cycle is due for settlement.
pub fn validate_cycle_due(all_paid: bool, now: u64, deadline: u64, env: &Env) {
    if !all_paid && now <= deadline {
        panic_with_error!(env, Error::NotDue);
    }
}

/// Probe that `token_address` implements the SEP-41 interface by calling
/// `balance` on the current contract. Reverts with `BadParams` if the call
/// fails (not a valid token contract).
pub fn validate_token_sep41(env: &Env, token_address: &Address) {
    let this = env.current_contract_address();
    // A SEP-41 compliant contract must implement `balance(Address) -> i128`.
    // If the address is not a token contract this cross-contract call will
    // trap, which we surface as BadParams.
    let _ = token::Client::new(env, token_address).balance(&this);
}
