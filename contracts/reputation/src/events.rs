#![allow(deprecated)]
//! Event emitters. Topics are `(symbol "rep", symbol "<action>")` — the shape
//! the app repo's indexer decodes.
//!
//! See the note in the circle contract's events module on why `publish` is
//! still used under soroban-sdk 28.

use crate::types::Reputation;
use soroban_sdk::{symbol_short, Address, Bytes, Env};

/// Emitted once when the contract is initialized, so monitors can see which
/// admin took control and detect front-running.
pub fn init(env: &Env, admin: &Address) {
    env.events()
        .publish((symbol_short!("rep"), symbol_short!("init")), admin.clone());
}

/// Emitted whenever a reporter is allowed or revoked. Security-relevant so
/// monitors can detect unauthorized reporter changes.
pub fn reporter_set(env: &Env, reporter: &Address, allowed: bool) {
    env.events().publish(
        (symbol_short!("rep"), symbol_short!("reporter")),
        (reporter.clone(), allowed),
    );
}

/// Emitted when the admin changes the record TTL. `record_ttl_ledgers` is the
/// new TTL applied to reputation records on write (`u32::MAX` = effectively
/// permanent, subject to network clamping).
pub fn record_ttl_set(env: &Env, record_ttl_ledgers: u32) {
    env.events().publish(
        (symbol_short!("rep"), symbol_short!("recordttl")),
        record_ttl_ledgers,
    );
}

pub fn completion(env: &Env, member: &Address, context: u64) {
    env.events().publish(
        (symbol_short!("rep"), symbol_short!("complete")),
        (member.clone(), context),
    );
}

pub fn defaulted(env: &Env, member: &Address, context: u64) {
    env.events().publish(
        (symbol_short!("rep"), symbol_short!("default")),
        (member.clone(), context),
    );
}

/// Emitted when an admin corrects a member's record. `before` and `after` are
/// the full `Reputation` structs; `reason_hash` is an arbitrary bytes value
/// (e.g. a SHA-256 of an off-chain justification document).
pub fn correction(
    env: &Env,
    member: &Address,
    before: &Reputation,
    after: &Reputation,
    reason_hash: &Bytes,
) {
    env.events().publish(
        (symbol_short!("rep"), symbol_short!("correct")),
        (
            member.clone(),
            before.clone(),
            after.clone(),
            reason_hash.clone(),
        ),
    );
}
