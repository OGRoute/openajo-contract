//! Storage keys and helpers for the circle contract.

use soroban_sdk::{contracttype, panic_with_error, Address, Env, Vec};
use ttl_helpers::{extend_persistent, extend_persistent_long, TTL_EXTEND};

use crate::errors::Error;
use crate::types::{Circle, GlobalConfig, MemberState};

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    /// GlobalConfig — instance storage.
    Config,
    /// u32 total circles ever created — instance storage.
    Count,
    /// Circle by id — persistent storage.
    Circle(u32),
    /// Vec<Address> members in join order — persistent storage.
    Members(u32),
    /// MemberState by (circle, address) — persistent storage.
    Member(u32, Address),
    /// bool contributed for (circle, cycle, address) — persistent storage,
    /// removed when the cycle settles.
    Paid(u32, u32, Address),
    /// Re-entrancy guard: set while settle_due_cycle is executing for this
    /// circle — instance storage.
    Settling(u32),
    /// u32 count of Open circles for a creator — persistent storage.
    OpenCircles(Address),
    /// Vec<Address> custom payout order set by creator — persistent storage.
    PayoutOrder(u32),
    /// i128 cumulative protocol fees transferred to the fee recipient across
    /// all settlements, reset on admin withdrawal (#261) — instance storage.
    TotalFees,
    /// bool: whether the token allow-list is enforced on create (#260).
    /// Instance storage.
    AllowlistEnabled,
    /// bool marker: a token address permitted when the allow-list is enabled
    /// (#260) — persistent storage.
    TokenAllowed(Address),
    /// bool marker: the creator has invited this address to join this
    /// invite-only circle (#38) — persistent storage. Written by `invite`,
    /// consumed (removed) when the address joins.
    Invited(u32, Address),
    /// bool: set while the admin has paused new funds entering (#34).
    /// Instance storage.
    Paused,
    /// bool: member opted out of auto-renewal for this circle.
    RenewalOptOut(u32, Address),
    /// bool: automatically create a successor when this circle completes.
    AutoRenew(u32),
    /// The completed circle that automatically created this circle.
    RenewalParent(u32),
}

/// Read the global config from instance storage.
pub fn read_config(env: &Env) -> GlobalConfig {
    env.storage()
        .instance()
        .get(&DataKey::Config)
        .unwrap_or_else(|| panic_with_error!(env, Error::NotInitialized))
}

/// Read a circle from persistent storage.
pub fn read_circle(env: &Env, id: u32) -> Circle {
    let circle = env
        .storage()
        .persistent()
        .get(&DataKey::Circle(id))
        .unwrap_or_else(|| panic_with_error!(env, Error::NotFound));
    let auto_renew_key = DataKey::AutoRenew(id);
    if env.storage().persistent().has(&auto_renew_key) {
        extend_persistent(env, &auto_renew_key);
    }
    circle
}

/// Write a circle to persistent storage and extend its TTL.
pub fn write_circle(env: &Env, id: u32, circle: &Circle) {
    let key = DataKey::Circle(id);
    env.storage().persistent().set(&key, circle);
    extend_persistent(env, &key);
}

/// Read the member list for a circle.
pub fn read_members(env: &Env, id: u32) -> Vec<Address> {
    env.storage()
        .persistent()
        .get(&DataKey::Members(id))
        .unwrap_or_else(|| panic_with_error!(env, Error::NotFound))
}

/// Write the member list for a circle and extend its TTL.
pub fn write_members(env: &Env, id: u32, members: &Vec<Address>) {
    let key = DataKey::Members(id);
    env.storage().persistent().set(&key, members);
    extend_persistent(env, &key);
}

/// Read a member's state.
pub fn read_member(env: &Env, id: u32, member: &Address) -> MemberState {
    let state = env
        .storage()
        .persistent()
        .get(&DataKey::Member(id, member.clone()))
        .unwrap_or_else(|| panic_with_error!(env, Error::NotMember));
    let renewal_key = DataKey::RenewalOptOut(id, member.clone());
    if env.storage().persistent().has(&renewal_key) {
        extend_persistent_long(env, &renewal_key);
    }
    state
}

/// Write a member's state and extend its TTL.
pub fn write_member(env: &Env, id: u32, member: &Address, state: &MemberState) {
    let key = DataKey::Member(id, member.clone());
    env.storage().persistent().set(&key, state);
    extend_persistent(env, &key);
    let renewal_key = DataKey::RenewalOptOut(id, member.clone());
    if env.storage().persistent().has(&renewal_key) {
        extend_persistent_long(env, &renewal_key);
    }
}

/// Assumed ledger close time, used to turn seconds into ledgers.
const LEDGER_SECS: u64 = 5;

/// Record that `member` has paid for `cycle` (#17).
///
/// The flag decides whether settlement slashes the member, so it is persistent
/// storage: if it ever outlives its TTL it is archived and has to be restored,
/// and is never silently read as "unpaid". Its TTL runs to the cycle deadline
/// plus grace, plus `TTL_EXTEND` to leave time for a late settlement, capped at
/// the network maximum.
pub fn write_paid(env: &Env, id: u32, cycle: u32, member: &Address, circle: &Circle) {
    let key = DataKey::Paid(id, cycle, member.clone());
    env.storage().persistent().set(&key, &true);

    let deadline = circle
        .started_at
        .saturating_add((u64::from(cycle) + 1).saturating_mul(circle.period_secs))
        .saturating_add(circle.grace_secs);
    let remaining = deadline.saturating_sub(env.ledger().timestamp());
    let ledgers = (remaining / LEDGER_SECS)
        .saturating_add(u64::from(TTL_EXTEND))
        .min(u64::from(env.storage().max_ttl())) as u32;
    env.storage()
        .persistent()
        .extend_ttl(&key, ledgers, ledgers);
}

/// Delete a `Paid` flag once its cycle is settled or skipped.
pub fn remove_paid(env: &Env, id: u32, cycle: u32, member: &Address) {
    env.storage()
        .persistent()
        .remove(&DataKey::Paid(id, cycle, member.clone()));
}

/// Check if a member has paid for a given cycle.
pub fn is_paid(env: &Env, id: u32, cycle: u32, member: &Address) -> bool {
    env.storage()
        .persistent()
        .get(&DataKey::Paid(id, cycle, member.clone()))
        .unwrap_or(false)
}

/// Whether `state` counts as paid for `cycle`: they contributed (or a
/// sponsor did via `contribute_for`), or a prepaid cycle is applied to it
/// (#40 #41). Prepaid cycles are normally consumed eagerly — applied to the
/// current cycle the moment it becomes current — so the `prepaid_cycles`
/// half of this check is the safety net for any path that reaches settlement
/// or a view with a prepaid balance not yet applied to `cycle`.
pub fn is_paid_or_prepaid(
    env: &Env,
    id: u32,
    cycle: u32,
    member: &Address,
    state: &MemberState,
) -> bool {
    is_paid(env, id, cycle, member) || state.prepaid_cycles > 0
}

/// Whether the creator has invited `member` to circle `id` (#38).
pub fn is_invited(env: &Env, id: u32, member: &Address) -> bool {
    env.storage()
        .persistent()
        .get(&DataKey::Invited(id, member.clone()))
        .unwrap_or(false)
}

/// Record an invitation and extend its TTL.
pub fn write_invite(env: &Env, id: u32, member: &Address) {
    let key = DataKey::Invited(id, member.clone());
    env.storage().persistent().set(&key, &true);
    extend_persistent(env, &key);
}

/// Consume an invitation (on join, or when the member record is deleted).
pub fn remove_invite(env: &Env, id: u32, member: &Address) {
    env.storage()
        .persistent()
        .remove(&DataKey::Invited(id, member.clone()));
}

/// Whether a member opted out of the circle's next automatic renewal.
pub fn renewal_opted_out(env: &Env, id: u32, member: &Address) -> bool {
    let key = DataKey::RenewalOptOut(id, member.clone());
    let opted_out = env.storage().persistent().get(&key).unwrap_or(false);
    if opted_out {
        extend_persistent_long(env, &key);
    }
    opted_out
}

/// Persist a member's opt-out until the circle completes.
pub fn write_renewal_opt_out(env: &Env, id: u32, member: &Address) {
    let key = DataKey::RenewalOptOut(id, member.clone());
    env.storage().persistent().set(&key, &true);
    extend_persistent_long(env, &key);
}

pub fn auto_renew(env: &Env, id: u32) -> bool {
    env.storage()
        .persistent()
        .get(&DataKey::AutoRenew(id))
        .unwrap_or(false)
}

pub fn set_auto_renew(env: &Env, id: u32) {
    let key = DataKey::AutoRenew(id);
    env.storage().persistent().set(&key, &true);
    extend_persistent(env, &key);
}

pub fn renewal_parent(env: &Env, id: u32) -> Option<u32> {
    let key = DataKey::RenewalParent(id);
    let parent = env.storage().persistent().get(&key);
    if parent.is_some() {
        extend_persistent(env, &key);
    }
    parent
}

pub fn set_renewal_parent(env: &Env, id: u32, parent_id: u32) {
    let key = DataKey::RenewalParent(id);
    env.storage().persistent().set(&key, &parent_id);
    extend_persistent(env, &key);
}

/// Read the custom payout order for a circle, if one has been set.
pub fn read_payout_order(env: &Env, id: u32) -> Option<Vec<Address>> {
    env.storage().persistent().get(&DataKey::PayoutOrder(id))
}

/// Write a custom payout order and extend its TTL.
pub fn write_payout_order(env: &Env, id: u32, order: &Vec<Address>) {
    let key = DataKey::PayoutOrder(id);
    env.storage().persistent().set(&key, order);
    extend_persistent(env, &key);
}
