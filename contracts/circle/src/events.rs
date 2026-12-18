#![allow(deprecated)]
//! Event emitters.
//!
//! Event shapes are the API contract for the app repo's indexer: topics are
//! `(symbol "circle", symbol "<action>")` and the data is a tuple. Do not
//! change topics or data tuples without coordinating there.
//!
//! soroban-sdk 28 deprecates `Events::publish` in favour of the
//! `#[contractevent]` macro, which emits a different wire format — the event
//! name becomes the first topic and the data becomes a struct. Adopting it is a
//! breaking change for every consumer, so it ships as its own coordinated
//! change (openajo-contract#12 / openajo-app#22) rather than riding along with
//! an SDK bump. The deprecated call is deliberate until then.

use soroban_sdk::{symbol_short, Address, BytesN, Env, Symbol, Vec};

/// Emitted once when the contract is initialized, with the admin that took
/// control and the reputation contract it reports to.
pub fn init(env: &Env, admin: &Address, reputation: &Address) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("init")),
        (admin.clone(), reputation.clone()),
    );
}

pub fn create(env: &Env, id: u32, creator: &Address) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("create")),
        (id, creator.clone()),
    );
}

pub fn join(env: &Env, id: u32, member: &Address) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("join")),
        (id, member.clone()),
    );
}

/// Emitted when the creator removes a member from an `Open` circle.
pub fn remove(env: &Env, id: u32, member: &Address) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("remove")),
        (id, member.clone()),
    );
}

pub fn start(env: &Env, id: u32) {
    env.events()
        .publish((symbol_short!("circle"), symbol_short!("start")), id);
}

pub fn contrib(env: &Env, id: u32, member: &Address, cycle: u32) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("contrib")),
        (id, member.clone(), cycle),
    );
}

pub fn slash(env: &Env, id: u32, member: &Address, amount: i128) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("slash")),
        (id, member.clone(), amount),
    );
}

pub fn defaulted(env: &Env, id: u32, member: &Address) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("default")),
        (id, member.clone()),
    );
}

/// Emitted when `settle_cycle` exits a member who reached the circle's
/// `max_misses`, with the deposit returned to them. Distinct from the
/// creator's `remove` and from `default`.
pub fn exited(env: &Env, id: u32, member: &Address, refund: i128) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("exited")),
        (id, member.clone(), refund),
    );
}

pub fn payout(env: &Env, id: u32, recipient: &Address, amount: i128, cycle: u32, fee: i128) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("payout")),
        (id, recipient.clone(), amount, cycle, fee),
    );
}

pub fn swap_pos(env: &Env, id: u32, a: &Address, b: &Address) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("swappos")),
        (id, a.clone(), b.clone()),
    );
}

pub fn complete(env: &Env, id: u32) {
    env.events()
        .publish((symbol_short!("circle"), symbol_short!("complete")), id);
}

pub fn cancel(env: &Env, id: u32) {
    env.events()
        .publish((symbol_short!("circle"), symbol_short!("cancel")), id);
}

/// Emitted once per settled cycle with a summary: who paid, how much was
/// slashed in total (this cycle only), and who received the payout (None in
/// the edge-case where every remaining member defaulted this cycle).
pub fn settle(
    env: &Env,
    id: u32,
    cycle: u32,
    payers: &Vec<Address>,
    slashed_total: i128,
    recipient: Option<Address>,
) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("settle")),
        (id, cycle, payers.clone(), slashed_total, recipient),
    );
}

pub fn keeper_reward(env: &Env, id: u32, keeper: &Address, amount: i128) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("keeperrew")),
        (id, keeper.clone(), amount),
    );
}

pub fn order_set(env: &Env, id: u32) {
    env.events()
        .publish((symbol_short!("circle"), symbol_short!("orderset")), id);
}

/// Emitted when the admin adds (`allowed = true`) or removes
/// (`allowed = false`) a token from the allow-list (#260).
pub fn token_allowed(env: &Env, token: &Address, allowed: bool) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("tokallow")),
        (token.clone(), allowed),
    );
}

/// Emitted when the admin enables or disables allow-list enforcement (#260).
pub fn allowlist_set(env: &Env, enabled: bool) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("allowset")),
        enabled,
    );
}

/// Emitted when the admin sets the flat per-circle creation fee (#217),
/// with the fee amount, the token it is charged in, and the recipient it
/// is forwarded to on each `create_circle`.
pub fn fee_updated(env: &Env, fee: i128, token: &Address, fee_recipient: &Address) {
    env.events().publish(
        (symbol_short!("circle"), Symbol::new(env, "fee_updated")),
        (fee, token.clone(), fee_recipient.clone()),
    );
}

/// Emitted when the creator cancels an `Open` (not yet full) circle (#223),
/// alongside `cancel`: how many members actually had a deposit refunded
/// (`refunded_count`, members with a zero deposit are not counted) versus
/// the total members in the circle at cancellation (`total_members`, which
/// is below `size` for every `Open` circle). Lets an indexer reconcile
/// partial-circle refunds without re-reading member state.
pub fn cancel_partial(env: &Env, id: u32, refunded_count: u32, total_members: u32) {
    env.events().publish(
        (
            symbol_short!("circle"),
            Symbol::new(env, "circle_cancelled_partial"),
        ),
        (id, refunded_count, total_members),
    );
}

/// Emitted when the admin skips a cycle with `force_skip_cycle` (#224),
/// with the circle, the cycle that was skipped, the pot carried into the
/// next cycle (this cycle's escrowed contributions plus any pot already
/// carried), and the recipient whose turn was forfeited (`None` in the
/// unreachable case where no active member was owed a payout).
pub fn cycle_skipped(
    env: &Env,
    id: u32,
    cycle: u32,
    carried_pot: i128,
    skipped_recipient: &Option<Address>,
) {
    env.events().publish(
        (symbol_short!("circle"), Symbol::new(env, "cycle_skipped")),
        (id, cycle, carried_pot, skipped_recipient.clone()),
    );
}

/// Emitted when the admin resets the cumulative fee counter, with the
/// recipient fees are streamed to and the total that was acknowledged (#261).
pub fn fees_withdrawn(env: &Env, recipient: &Address, amount: i128) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("feewdraw")),
        (recipient.clone(), amount),
    );
}

/// Emitted when the admin replaces the contract Wasm (#30). `new_wasm_hash`
/// is the hash installed with `env.deployer().update_current_contract_wasm`.
pub fn upgrade(env: &Env, new_wasm_hash: &BytesN<32>) {
    env.events().publish(
        (symbol_short!("circle"), Symbol::new(env, "upgrade")),
        new_wasm_hash.clone(),
    );
}

/// Emitted when the current admin proposes a new admin (#32). The proposal
/// takes effect only after `accept_admin` is called by `new_admin`.
pub fn admin_proposed(env: &Env, new_admin: &Address) {
    env.events().publish(
        (symbol_short!("circle"), Symbol::new(env, "propose_admin")),
        new_admin.clone(),
    );
}

/// Emitted when the proposed admin accepts the transfer and becomes the
/// stored admin (#32).
pub fn admin_accepted(env: &Env, new_admin: &Address) {
    env.events().publish(
        (symbol_short!("circle"), Symbol::new(env, "accept_admin")),
        new_admin.clone(),
    );
}
