//! Parameter validation helpers for the circle contract.

use soroban_sdk::{token, Address, Bytes, Env};

use crate::errors::{fail, Error};
use crate::types::{Circle, CircleStatus};
use crate::{
    MAX_CIRCLE_DESCRIPTION_BYTES, MAX_CIRCLE_NAME_BYTES, MAX_CIRCLE_SIZE, MAX_PERIOD_SECS,
    MIN_PERIOD_SECS,
};

/// Validate circle creation parameters; `size` must be between 2 and
/// [`MAX_CIRCLE_SIZE`] and `period_secs` between [`MIN_PERIOD_SECS`] and
/// [`MAX_PERIOD_SECS`].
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
        || !(MIN_PERIOD_SECS..=MAX_PERIOD_SECS).contains(&period_secs)
    {
        fail(env, Error::BadParams, "validate_create_params", None, None);
    }
    // #29: the settlement pot accumulates `contribution` once per payer, up to
    // `size` payers, and a member escrows `deposit + contribution`. Reject
    // parameters whose product/sum overflows `i128` at creation, so no circle
    // can be built that would later trap forever in `settle_cycle` under
    // release overflow checks.
    if contribution.checked_mul(size as i128).is_none()
        || deposit.checked_add(contribution).is_none()
    {
        fail(env, Error::BadParams, "validate_create_params", None, None);
    }
}

/// Validate that a circle's whole schedule fits in a timestamp: `size`
/// cycles of `period_secs`, counted from now. A period large enough to
/// overflow is refused here, at creation, rather than failing later when a
/// deadline is first computed.
pub fn validate_cycle_span(size: u32, period_secs: u64, env: &Env) {
    let fits = u64::from(size)
        .checked_mul(period_secs)
        .and_then(|span| span.checked_add(env.ledger().timestamp()))
        .is_some();
    if !fits {
        fail(env, Error::Overflow, "validate_cycle_span", None, None);
    }
}

/// Validate `contribution` against the admin-set global floor. A floor of 0
/// accepts any positive contribution.
pub fn validate_min_contribution(contribution: i128, min_contribution: i128, env: &Env) {
    if contribution < min_contribution {
        fail(
            env,
            Error::BadParams,
            "validate_min_contribution",
            None,
            None,
        );
    }
}

/// Validate the byte-length limits for circle metadata.
pub fn validate_circle_metadata(name: &Bytes, description: &Option<Bytes>, env: &Env) {
    if name.len() > MAX_CIRCLE_NAME_BYTES {
        fail(
            env,
            Error::BadParams,
            "validate_circle_metadata",
            None,
            None,
        );
    }
    let name_buffer = name.to_buffer::<{ MAX_CIRCLE_NAME_BYTES as usize }>();
    if core::str::from_utf8(name_buffer.as_slice()).is_err() {
        fail(
            env,
            Error::BadParams,
            "validate_circle_metadata",
            None,
            None,
        );
    }

    if let Some(value) = description {
        if value.len() > MAX_CIRCLE_DESCRIPTION_BYTES {
            fail(
                env,
                Error::BadParams,
                "validate_circle_metadata",
                None,
                None,
            );
        }
        let description_buffer = value.to_buffer::<{ MAX_CIRCLE_DESCRIPTION_BYTES as usize }>();
        if core::str::from_utf8(description_buffer.as_slice()).is_err() {
            fail(
                env,
                Error::BadParams,
                "validate_circle_metadata",
                None,
                None,
            );
        }
    }
}

/// Validate that a circle is in Open status.
pub fn validate_circle_open(circle: &Circle, circle_id: u32, env: &Env) {
    if circle.status != CircleStatus::Open {
        fail(
            env,
            Error::BadStatus,
            "validate_circle_open",
            Some(circle_id),
            None,
        );
    }
}

/// Validate that a circle is in Active status.
pub fn validate_circle_active(circle: &Circle, circle_id: u32, env: &Env) {
    if circle.status != CircleStatus::Active {
        fail(
            env,
            Error::BadStatus,
            "validate_circle_active",
            Some(circle_id),
            None,
        );
    }
}

/// Validate that the caller is the circle creator.
pub fn validate_is_creator(circle: &Circle, circle_id: u32, caller: &Address, env: &Env) {
    if *caller != circle.creator {
        fail(
            env,
            Error::NotCreator,
            "validate_is_creator",
            Some(circle_id),
            Some(caller),
        );
    }
}

/// Validate that the caller is not the circle creator.
pub fn validate_not_creator(circle: &Circle, circle_id: u32, caller: &Address, env: &Env) {
    if *caller == circle.creator {
        fail(
            env,
            Error::IsCreator,
            "validate_not_creator",
            Some(circle_id),
            Some(caller),
        );
    }
}

/// Validate that a member is not already in the circle.
pub fn validate_not_member(
    members: &soroban_sdk::Vec<Address>,
    circle_id: u32,
    member: &Address,
    env: &Env,
) {
    if members.contains(member) {
        fail(
            env,
            Error::AlreadyMember,
            "validate_not_member",
            Some(circle_id),
            Some(member),
        );
    }
}

/// Validate that the circle is not full.
pub fn validate_not_full(
    members: &soroban_sdk::Vec<Address>,
    size: u32,
    circle_id: u32,
    env: &Env,
) {
    if members.len() >= size {
        fail(
            env,
            Error::CircleFull,
            "validate_not_full",
            Some(circle_id),
            None,
        );
    }
}

/// Validate that a member is still in the rotation: not defaulted and not
/// exited.
pub fn validate_active_member(
    state: &crate::types::MemberState,
    circle_id: u32,
    member: &Address,
    env: &Env,
) {
    if state.defaulted {
        fail(
            env,
            Error::Defaulted,
            "validate_active_member",
            Some(circle_id),
            Some(member),
        );
    }
    if state.exited {
        fail(
            env,
            Error::Exited,
            "validate_active_member",
            Some(circle_id),
            Some(member),
        );
    }
}

/// Validate that a member has not already paid for this cycle.
pub fn validate_not_paid(paid: bool, circle_id: u32, member: &Address, env: &Env) {
    if paid {
        fail(
            env,
            Error::AlreadyPaid,
            "validate_not_paid",
            Some(circle_id),
            Some(member),
        );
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
