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

use soroban_sdk::{symbol_short, Address, Env, Symbol, Vec};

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

/// Emitted when the admin pauses or unpauses the contract (#34).
pub fn paused(env: &Env, paused: bool) {
    env.events()
        .publish((symbol_short!("circle"), symbol_short!("paused")), paused);
}

/// Emitted when an unfilled circle is expired after its join deadline (#35),
/// alongside the usual `cancel` events.
pub fn expire(env: &Env, id: u32) {
    env.events()
        .publish((symbol_short!("circle"), symbol_short!("expire")), id);
}

/// Emitted when the creator role of an `Open` circle moves (#36).
pub fn creator_transferred(env: &Env, id: u32, from: &Address, to: &Address) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("creator")),
        (id, from.clone(), to.clone()),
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

/// Emitted when the creator invites an address to an invite-only circle
/// (#38), with the circle, the creator who issued the invite and the
/// invited address. Additive: consumers that do not know this topic ignore
/// it, and the `join` event stays the one that records membership.
pub fn invite(env: &Env, id: u32, creator: &Address, member: &Address) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("invite")),
        (id, creator.clone(), member.clone()),
    );
}

/// Emitted when a sponsor pays a member's contribution via
/// `contribute_for` (#40), with both addresses and the cycle. Additive:
/// the plain `contrib` event is still emitted for the credited member, so
/// existing indexer consumers keep working unchanged; this event is the
/// one that names the payer.
pub fn contrib_for(env: &Env, id: u32, payer: &Address, member: &Address, cycle: u32) {
    env.events().publish(
        (symbol_short!("circle"), Symbol::new(env, "contrib_for")),
        (id, payer.clone(), member.clone(), cycle),
    );
}

/// Emitted when a member prepays contributions for several cycles via
/// `prepay_contribution` (#41), with the number of cycles funded and the
/// total amount escrowed for them.
pub fn prepaid(env: &Env, id: u32, member: &Address, cycles: u32, amount: i128) {
    env.events().publish(
        (symbol_short!("circle"), symbol_short!("prepaid")),
        (id, member.clone(), cycles, amount),
    );
}

/// Emitted when unused prepaid cycles are refunded because a circle
/// completed before they were consumed (#41), with the amount returned to
/// the member.
pub fn prepaid_refunded(env: &Env, id: u32, member: &Address, amount: i128) {
    env.events().publish(
        (
            symbol_short!("circle"),
            Symbol::new(env, "prepaid_refunded"),
        ),
        (id, member.clone(), amount),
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
