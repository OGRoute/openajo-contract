//! Event emitters. Topics are `(symbol "rep", symbol "<action>")` — the shape
//! the app repo's indexer decodes. Do not change topics or data without
//! coordinating there.
//!
//! Each event is a `#[contractevent]` with fixed topics and a `vec` or
//! `single-value` data format, so field order is the wire order. See
//! `docs/reference/events.md`; `test_events.rs` pins every shape.

use crate::types::{Reputation, ReputationTier};
use soroban_sdk::{contractevent, Address, Bytes, BytesN, Env};

#[contractevent(topics = ["rep", "init"], data_format = "single-value")]
pub struct RepInit {
    pub admin: Address,
}

#[contractevent(topics = ["rep", "reporter"], data_format = "vec")]
pub struct RepReporterSet {
    pub reporter: Address,
    pub allowed: bool,
}

#[contractevent(topics = ["rep", "recordttl"], data_format = "single-value")]
pub struct RepRecordTtlSet {
    pub record_ttl_ledgers: u32,
}

#[contractevent(topics = ["rep", "complete"], data_format = "vec")]
pub struct RepCompletion {
    pub member: Address,
    pub context: u64,
}

#[contractevent(topics = ["rep", "default"], data_format = "vec")]
pub struct RepDefaulted {
    pub member: Address,
    pub context: u64,
}

#[contractevent(topics = ["rep", "correct"], data_format = "vec")]
pub struct RepCorrection {
    pub member: Address,
    pub before: Reputation,
    pub after: Reputation,
    pub reason_hash: Bytes,
}

#[contractevent(topics = ["rep", "tier"], data_format = "vec")]
pub struct RepTierChanged {
    pub member: Address,
    pub previous: ReputationTier,
    pub current: ReputationTier,
    pub score: u32,
}

#[contractevent(topics = ["rep", "tiers"], data_format = "vec")]
pub struct RepTierThresholdsSet {
    pub silver: u32,
    pub gold: u32,
}

#[contractevent(topics = ["rep", "upgrade"], data_format = "single-value")]
pub struct RepUpgrade {
    pub new_wasm_hash: BytesN<32>,
}

#[contractevent(topics = ["rep", "propose_admin"], data_format = "single-value")]
pub struct RepAdminProposed {
    pub new_admin: Address,
}

#[contractevent(topics = ["rep", "accept_admin"], data_format = "single-value")]
pub struct RepAdminAccepted {
    pub new_admin: Address,
}

/// Emitted once when the contract is initialized, so monitors can see which
/// admin took control and detect front-running.
pub fn init(env: &Env, admin: &Address) {
    RepInit {
        admin: admin.clone(),
    }
    .publish(env);
}

/// Emitted whenever a reporter is allowed or revoked. Security-relevant so
/// monitors can detect unauthorized reporter changes.
pub fn reporter_set(env: &Env, reporter: &Address, allowed: bool) {
    RepReporterSet {
        reporter: reporter.clone(),
        allowed,
    }
    .publish(env);
}

/// Emitted when the admin changes the record TTL. `record_ttl_ledgers` is the
/// new TTL applied to reputation records on write (`u32::MAX` = effectively
/// permanent, subject to network clamping).
pub fn record_ttl_set(env: &Env, record_ttl_ledgers: u32) {
    RepRecordTtlSet { record_ttl_ledgers }.publish(env);
}

pub fn completion(env: &Env, member: &Address, context: u64) {
    RepCompletion {
        member: member.clone(),
        context,
    }
    .publish(env);
}

pub fn defaulted(env: &Env, member: &Address, context: u64) {
    RepDefaulted {
        member: member.clone(),
        context,
    }
    .publish(env);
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
    RepCorrection {
        member: member.clone(),
        before: before.clone(),
        after: after.clone(),
        reason_hash: reason_hash.clone(),
    }
    .publish(env);
}

/// Emitted when a member's reputation tier changes (#353).
pub fn tier_changed(
    env: &Env,
    member: &Address,
    previous: &ReputationTier,
    current: &ReputationTier,
    score: u32,
) {
    RepTierChanged {
        member: member.clone(),
        previous: previous.clone(),
        current: current.clone(),
        score,
    }
    .publish(env);
}

/// Emitted when the admin replaces the contract Wasm (#31). `new_wasm_hash`
/// is the hash installed with `env.deployer().update_current_contract_wasm`.
pub fn upgrade(env: &Env, new_wasm_hash: &BytesN<32>) {
    RepUpgrade {
        new_wasm_hash: new_wasm_hash.clone(),
    }
    .publish(env);
}

/// Emitted when the admin sets the silver/gold tier thresholds (#353).
pub fn tier_thresholds_set(env: &Env, silver: u32, gold: u32) {
    RepTierThresholdsSet { silver, gold }.publish(env);
}

/// Emitted when the current admin proposes a new admin (#33). The proposal
/// takes effect only after `accept_admin` is called by `new_admin`.
pub fn admin_proposed(env: &Env, new_admin: &Address) {
    RepAdminProposed {
        new_admin: new_admin.clone(),
    }
    .publish(env);
}

/// Emitted when the proposed admin accepts the transfer and becomes the
/// stored admin (#33).
pub fn admin_accepted(env: &Env, new_admin: &Address) {
    RepAdminAccepted {
        new_admin: new_admin.clone(),
    }
    .publish(env);
}
