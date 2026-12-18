#![allow(deprecated)]
//! Event emitters. Topics are `(symbol "rep", symbol "<action>")` — the shape
//! the app repo's indexer decodes.
//!
//! See the note in the circle contract's events module on why `publish` is
//! still used under soroban-sdk 28.

use crate::types::Reputation;
use soroban_sdk::{symbol_short, Address, Bytes, BytesN, Env, Symbol};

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

/// Emitted when the admin replaces the contract Wasm (#31). `new_wasm_hash`
/// is the hash installed with `env.deployer().update_current_contract_wasm`.
pub fn upgrade(env: &Env, new_wasm_hash: &BytesN<32>) {
    env.events().publish(
        (symbol_short!("rep"), Symbol::new(env, "upgrade")),
        new_wasm_hash.clone(),
    );
}

/// Emitted when the current admin proposes a new admin (#33). The proposal
/// takes effect only after `accept_admin` is called by `new_admin`.
pub fn admin_proposed(env: &Env, new_admin: &Address) {
    env.events().publish(
        (symbol_short!("rep"), Symbol::new(env, "propose_admin")),
        new_admin.clone(),
    );
}

/// Emitted when the proposed admin accepts the transfer and becomes the
/// stored admin (#33).
pub fn admin_accepted(env: &Env, new_admin: &Address) {
    env.events().publish(
        (symbol_short!("rep"), Symbol::new(env, "accept_admin")),
        new_admin.clone(),
    );
}
