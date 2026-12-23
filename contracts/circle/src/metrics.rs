//! Protocol-level metrics for off-chain monitoring (#345).
//!
//! The contract keeps three counters in instance storage and emits one
//! `("circle", "metrics")` event every `metrics_interval` settlements:
//!
//! - `active_circles`: bumped when a circle activates, dropped when it
//!   completes (the only way out of `Active`);
//! - `settlements`: bumped by every settled cycle (a force-skipped cycle pays
//!   nobody and is not one);
//! - `total_locked`: read from the token itself at emission time. The contract
//!   holds nothing but escrow (fees are paid out as they accrue), so its
//!   balance of a token is what it has locked in that token. Tokens sent to it
//!   directly would be counted too.
//!
//! The interval is `0` (off) until the admin sets it, so deployments that do
//! not opt in see no new events. An indexer turns the stream into a time
//! series keyed by token and `settlements`.

use soroban_sdk::{contracttype, token, Address, Env};

use crate::storage::DataKey;

/// A point-in-time reading of the counters.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Metrics {
    pub active_circles: u32,
    pub total_circles: u32,
    pub settlements: u64,
    /// Settlements between events; 0 = no events.
    pub interval: u32,
}

pub fn read(env: &Env) -> Metrics {
    let inst = env.storage().instance();
    Metrics {
        active_circles: inst.get(&DataKey::ActiveCircles).unwrap_or(0),
        total_circles: inst.get(&DataKey::Count).unwrap_or(0),
        settlements: inst.get(&DataKey::Settlements).unwrap_or(0),
        interval: inst.get(&DataKey::MetricsInterval).unwrap_or(0),
    }
}

pub fn set_interval(env: &Env, interval: u32) {
    env.storage()
        .instance()
        .set(&DataKey::MetricsInterval, &interval);
}

/// A circle just became `Active`.
pub fn circle_activated(env: &Env) {
    let n: u32 = env
        .storage()
        .instance()
        .get(&DataKey::ActiveCircles)
        .unwrap_or(0);
    env.storage()
        .instance()
        .set(&DataKey::ActiveCircles, &(n + 1));
}

/// An `Active` circle just became `Completed`.
pub fn circle_completed(env: &Env) {
    let n: u32 = env
        .storage()
        .instance()
        .get(&DataKey::ActiveCircles)
        .unwrap_or(0);
    env.storage()
        .instance()
        .set(&DataKey::ActiveCircles, &n.saturating_sub(1));
}

/// A cycle was settled: count it and, on every `interval`-th one, publish the
/// snapshot. Call after the circle's final state for this settlement is known.
pub fn settlement_processed(env: &Env, circle_token: &Address) {
    let m = read(env);
    let settlements = m.settlements + 1;
    env.storage()
        .instance()
        .set(&DataKey::Settlements, &settlements);
    if m.interval > 0 && settlements.is_multiple_of(m.interval as u64) {
        let locked = token::Client::new(env, circle_token).balance(&env.current_contract_address());
        crate::events::metrics(
            env,
            circle_token,
            m.active_circles,
            m.total_circles,
            settlements,
            locked,
        );
    }
}
