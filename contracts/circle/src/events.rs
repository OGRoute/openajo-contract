//! Event emitters. Topics are `(symbol "circle", symbol "<action>")` — the shape
//! the app repo's indexer decodes. Do not change topics or data without
//! coordinating there.
//!
//! Each event is a `#[contractevent]` with fixed topics and a `vec` or
//! `single-value` data format, so field order is the wire order. See
//! `docs/reference/events.md`; `test_events.rs` pins every shape.

use soroban_sdk::{contractevent, Address, BytesN, Env, Vec};

#[contractevent(topics = ["circle", "init"], data_format = "vec")]
pub struct CircleInit {
    pub admin: Address,
    pub reputation: Address,
}

/// A reputation report did not go through (#20). Funds moved regardless; the
/// reputation admin can repair the record with `correct`.
#[contractevent(topics = ["circle", "report_failed"], data_format = "vec")]
pub struct CircleReportFailed {
    pub id: u32,
    pub member: Address,
    /// `true` for a default, `false` for a completion.
    pub was_default: bool,
}

pub fn report_failed(env: &Env, id: u32, member: &Address, was_default: bool) {
    CircleReportFailed {
        id,
        member: member.clone(),
        was_default,
    }
    .publish(env);
}

/// Periodic protocol health snapshot (#345): one event every
/// `metrics_interval` settlements, per the settled circle's token.
#[contractevent(topics = ["circle", "metrics"], data_format = "vec")]
pub struct CircleMetrics {
    /// Token of the circle whose settlement triggered the snapshot.
    pub token: Address,
    /// Circles currently `Active`, across all tokens.
    pub active_circles: u32,
    /// Circles ever created, across all tokens.
    pub total_circles: u32,
    /// Settlements processed since deployment (a skipped cycle is not one).
    pub settlements: u64,
    /// The contract's balance of `token`: everything it escrows in it.
    pub total_locked: i128,
}

#[contractevent(topics = ["circle", "create"], data_format = "vec")]
pub struct CircleCreate {
    pub id: u32,
    pub creator: Address,
}

#[contractevent(topics = ["circle", "join"], data_format = "vec")]
pub struct CircleJoin {
    pub id: u32,
    pub member: Address,
}

#[contractevent(topics = ["circle", "leave"], data_format = "vec")]
pub struct CircleLeave {
    pub id: u32,
    pub member: Address,
}

#[contractevent(topics = ["circle", "remove"], data_format = "vec")]
pub struct CircleRemove {
    pub id: u32,
    pub member: Address,
}

#[contractevent(topics = ["circle", "paused"], data_format = "single-value")]
pub struct CirclePaused {
    pub paused: bool,
}

#[contractevent(topics = ["circle", "expire"], data_format = "single-value")]
pub struct CircleExpire {
    pub id: u32,
}

#[contractevent(topics = ["circle", "creator"], data_format = "vec")]
pub struct CircleCreatorTransferred {
    pub id: u32,
    pub from: Address,
    pub to: Address,
}

#[contractevent(topics = ["circle", "received"], data_format = "vec")]
pub struct CircleReceived {
    pub id: u32,
    pub token: Address,
    pub from: Address,
    pub member: Address,
    pub amount: i128,
}

#[contractevent(topics = ["circle", "anchor_set"], data_format = "vec")]
pub struct CircleAnchorSet {
    pub anchor: Address,
    pub allowed: bool,
}

#[contractevent(topics = ["circle", "anchor_open"], data_format = "vec")]
pub struct CircleAnchorOpen {
    pub id: u32,
    pub anchor: Address,
    pub member: Address,
    pub deposit_ref: BytesN<32>,
    pub expires_at: u64,
}

#[contractevent(topics = ["circle", "anchor_conf"], data_format = "vec")]
pub struct CircleAnchorConfirmed {
    pub id: u32,
    pub anchor: Address,
    pub member: Address,
    pub deposit_ref: BytesN<32>,
    pub amount: i128,
}

#[contractevent(topics = ["circle", "anchor_exp"], data_format = "vec")]
pub struct CircleAnchorExpired {
    pub id: u32,
    pub anchor: Address,
    pub member: Address,
    pub deposit_ref: BytesN<32>,
}

#[contractevent(topics = ["circle", "start"], data_format = "single-value")]
pub struct CircleStart {
    pub id: u32,
}

#[contractevent(topics = ["circle", "circle_activated"], data_format = "vec")]
pub struct CircleActivated {
    pub id: u32,
    pub started_at: u64,
    pub member_count: u32,
}

#[contractevent(topics = ["circle", "contrib"], data_format = "vec")]
pub struct CircleContrib {
    pub id: u32,
    pub member: Address,
    pub cycle: u32,
}

#[contractevent(topics = ["circle", "bonus"], data_format = "vec")]
pub struct CircleEarlyBonus {
    pub id: u32,
    pub member: Address,
    pub amount: i128,
    pub cycle: u32,
}

#[contractevent(topics = ["circle", "invite"], data_format = "vec")]
pub struct CircleInvite {
    pub id: u32,
    pub creator: Address,
    pub member: Address,
}

#[contractevent(topics = ["circle", "contrib_for"], data_format = "vec")]
pub struct CircleContribFor {
    pub id: u32,
    pub payer: Address,
    pub member: Address,
    pub cycle: u32,
}

#[contractevent(topics = ["circle", "prepaid"], data_format = "vec")]
pub struct CirclePrepaid {
    pub id: u32,
    pub member: Address,
    pub cycles: u32,
    pub amount: i128,
}

#[contractevent(topics = ["circle", "prepaid_refunded"], data_format = "vec")]
pub struct CirclePrepaidRefunded {
    pub id: u32,
    pub member: Address,
    pub amount: i128,
}

/// A deposit or contribution returned to `member` (#26). Emitted once per
/// refund transfer: for each deposit returned by `cancel`, for each deposit
/// returned when a circle completes, and for the payer refunds in
/// `settle_cycle`'s all-defaulted branch. Additive — the existing `cancel`,
/// `cancel_partial`, `complete` and `settle` events are unchanged, so indexers
/// that do not know this topic keep working; new ones can show refunds and
/// reconcile balances per transfer.
#[contractevent(topics = ["circle", "refund"], data_format = "vec")]
pub struct CircleRefund {
    pub id: u32,
    pub member: Address,
    pub amount: i128,
}

#[contractevent(topics = ["circle", "slash"], data_format = "vec")]
pub struct CircleSlash {
    pub id: u32,
    pub member: Address,
    pub amount: i128,
}

#[contractevent(topics = ["circle", "default"], data_format = "vec")]
pub struct CircleDefaulted {
    pub id: u32,
    pub member: Address,
}

#[contractevent(topics = ["circle", "exited"], data_format = "vec")]
pub struct CircleExited {
    pub id: u32,
    pub member: Address,
    pub refund: i128,
}

#[contractevent(topics = ["circle", "payout"], data_format = "vec")]
pub struct CirclePayout {
    pub id: u32,
    pub recipient: Address,
    pub amount: i128,
    pub cycle: u32,
    pub fee: i128,
}

#[contractevent(topics = ["circle", "swappos"], data_format = "vec")]
pub struct CircleSwapPos {
    pub id: u32,
    pub a: Address,
    pub b: Address,
}

#[contractevent(topics = ["circle", "complete"], data_format = "single-value")]
pub struct CircleComplete {
    pub id: u32,
}

#[contractevent(topics = ["circle", "cancel"], data_format = "single-value")]
pub struct CircleCancel {
    pub id: u32,
}

#[contractevent(topics = ["circle", "settle"], data_format = "vec")]
pub struct CircleSettle {
    pub id: u32,
    pub cycle: u32,
    pub payers: Vec<Address>,
    pub slashed_total: i128,
    pub recipient: Option<Address>,
}

#[contractevent(topics = ["circle", "keeperrew"], data_format = "vec")]
pub struct CircleKeeperReward {
    pub id: u32,
    pub keeper: Address,
    pub amount: i128,
}

#[contractevent(topics = ["circle", "orderset"], data_format = "single-value")]
pub struct CircleOrderSet {
    pub id: u32,
}

#[contractevent(topics = ["circle", "tokallow"], data_format = "vec")]
pub struct CircleTokenAllowed {
    pub token: Address,
    pub allowed: bool,
}

#[contractevent(topics = ["circle", "allowset"], data_format = "single-value")]
pub struct CircleAllowlistSet {
    pub enabled: bool,
}

#[contractevent(topics = ["circle", "fee_updated"], data_format = "vec")]
pub struct CircleFeeUpdated {
    pub fee: i128,
    pub token: Address,
    pub fee_recipient: Address,
}

#[contractevent(topics = ["circle", "circle_cancelled_partial"], data_format = "vec")]
pub struct CircleCancelPartial {
    pub id: u32,
    pub refunded_count: u32,
    pub total_members: u32,
}

#[contractevent(topics = ["circle", "cycle_skipped"], data_format = "vec")]
pub struct CircleCycleSkipped {
    pub id: u32,
    pub cycle: u32,
    pub carried_pot: i128,
    pub skipped_recipient: Option<Address>,
}

#[contractevent(topics = ["circle", "feewdraw"], data_format = "vec")]
pub struct CircleFeesWithdrawn {
    pub recipient: Address,
    pub amount: i128,
}

#[contractevent(topics = ["circle", "disputed"], data_format = "vec")]
pub struct CircleDisputed {
    pub id: u32,
    pub cycle: u32,
    pub disputer: Address,
}

#[contractevent(topics = ["circle", "resume"], data_format = "vec")]
pub struct CircleResumed {
    pub id: u32,
    pub admin: Address,
}

#[contractevent(topics = ["circle", "stalled"], data_format = "vec")]
pub struct CircleStalled {
    pub id: u32,
    pub admin: Address,
}

#[contractevent(topics = ["circle", "referral"], data_format = "vec")]
pub struct CircleReferral {
    pub id: u32,
    pub referrer: Address,
    pub amount: i128,
}

#[contractevent(topics = ["circle", "xfermem"], data_format = "vec")]
pub struct CircleMemberTransferred {
    pub id: u32,
    pub old_member: Address,
    pub new_member: Address,
}

#[contractevent(topics = ["circle", "delcont"], data_format = "vec")]
pub struct CircleDelegateContribution {
    pub id: u32,
    pub payer: Address,
    pub on_behalf_of: Address,
    pub cycle: u32,
}

#[contractevent(topics = ["circle", "recurred"], data_format = "vec")]
pub struct CircleRecurred {
    pub previous_id: u32,
    pub new_id: u32,
}

#[contractevent(topics = ["circle", "renewal_optout"], data_format = "vec")]
pub struct CircleRenewalOptOut {
    pub id: u32,
    pub member: Address,
}

#[contractevent(topics = ["circle", "upgrade"], data_format = "single-value")]
pub struct CircleUpgrade {
    pub new_wasm_hash: BytesN<32>,
}

#[contractevent(topics = ["circle", "propose_admin"], data_format = "single-value")]
pub struct CircleAdminProposed {
    pub new_admin: Address,
}

#[contractevent(topics = ["circle", "accept_admin"], data_format = "single-value")]
pub struct CircleAdminAccepted {
    pub new_admin: Address,
}

/// Emitted once when the contract is initialized, with the admin that took
/// control and the reputation contract it reports to.
pub fn init(env: &Env, admin: &Address, reputation: &Address) {
    CircleInit {
        admin: admin.clone(),
        reputation: reputation.clone(),
    }
    .publish(env);
}

pub fn create(env: &Env, id: u32, creator: &Address) {
    CircleCreate {
        id,
        creator: creator.clone(),
    }
    .publish(env);
}

pub fn join(env: &Env, id: u32, member: &Address) {
    CircleJoin {
        id,
        member: member.clone(),
    }
    .publish(env);
}

/// Emitted when a member leaves an `Open` circle and takes the deposit back.
/// A sole creator leaving cancels the circle instead, which emits `cancel`.
pub fn leave(env: &Env, id: u32, member: &Address) {
    CircleLeave {
        id,
        member: member.clone(),
    }
    .publish(env);
}

/// Emitted when the creator removes a member from an `Open` circle.
pub fn remove(env: &Env, id: u32, member: &Address) {
    CircleRemove {
        id,
        member: member.clone(),
    }
    .publish(env);
}

/// Emitted when the admin pauses or unpauses the contract (#34).
pub fn paused(env: &Env, paused: bool) {
    CirclePaused { paused }.publish(env);
}

/// Emitted when an unfilled circle is expired after its join deadline (#35),
/// alongside the usual `cancel` events.
pub fn expire(env: &Env, id: u32) {
    CircleExpire { id }.publish(env);
}

/// Emitted when the creator role of an `Open` circle moves (#36).
pub fn creator_transferred(env: &Env, id: u32, from: &Address, to: &Address) {
    CircleCreatorTransferred {
        id,
        from: from.clone(),
        to: to.clone(),
    }
    .publish(env);
}

pub fn start(env: &Env, id: u32) {
    CircleStart { id }.publish(env);
}

/// Emitted when a circle transitions `Open` -> `Active` (#233): the last
/// member joined and `size` was reached. Carries the effective `started_at`
/// (`max(ledger timestamp, start_at)`) and the `member_count` at activation
/// (always equal to the circle's `size`) so an indexer can record when the
/// circle went live without polling the circle afterwards. Emitted alongside
/// the legacy bare-id `start` event, which is kept for existing consumers.
pub fn activated(env: &Env, id: u32, started_at: u64, member_count: u32) {
    CircleActivated {
        id,
        started_at,
        member_count,
    }
    .publish(env);
}

pub fn contrib(env: &Env, id: u32, member: &Address, cycle: u32) {
    CircleContrib {
        id,
        member: member.clone(),
        cycle,
    }
    .publish(env);
}

/// Emitted when an early contribution earns a bonus from the token pool.
pub fn early_bonus(env: &Env, id: u32, member: &Address, amount: i128, cycle: u32) {
    CircleEarlyBonus {
        id,
        member: member.clone(),
        amount,
        cycle,
    }
    .publish(env);
}

/// Emitted when the creator invites an address to an invite-only circle
/// (#38), with the circle, the creator who issued the invite and the
/// invited address. Additive: consumers that do not know this topic ignore
/// it, and the `join` event stays the one that records membership.
pub fn invite(env: &Env, id: u32, creator: &Address, member: &Address) {
    CircleInvite {
        id,
        creator: creator.clone(),
        member: member.clone(),
    }
    .publish(env);
}

/// Emitted when a sponsor pays a member's contribution via
/// `contribute_for` (#40), with both addresses and the cycle. Additive:
/// the plain `contrib` event is still emitted for the credited member, so
/// existing indexer consumers keep working unchanged; this event is the
/// one that names the payer.
pub fn contrib_for(env: &Env, id: u32, payer: &Address, member: &Address, cycle: u32) {
    CircleContribFor {
        id,
        payer: payer.clone(),
        member: member.clone(),
        cycle,
    }
    .publish(env);
}

/// Emitted by `receive_transfer` (#342) once an incoming transfer has been
/// matched to a circle and credited. The plain `contrib` event is emitted too,
/// so existing consumers are unaffected; this one adds the token and amount the
/// transfer carried.
pub fn received(
    env: &Env,
    id: u32,
    token: &Address,
    from: &Address,
    member: &Address,
    amount: i128,
) {
    CircleReceived {
        id,
        token: token.clone(),
        from: from.clone(),
        member: member.clone(),
        amount,
    }
    .publish(env);
}

/// Emitted when a member prepays contributions for several cycles via
/// `prepay_contribution` (#41), with the number of cycles funded and the
/// total amount escrowed for them.
pub fn prepaid(env: &Env, id: u32, member: &Address, cycles: u32, amount: i128) {
    CirclePrepaid {
        id,
        member: member.clone(),
        cycles,
        amount,
    }
    .publish(env);
}

/// Emitted when unused prepaid cycles are refunded because a circle
/// completed before they were consumed (#41), with the amount returned to
/// the member.
pub fn prepaid_refunded(env: &Env, id: u32, member: &Address, amount: i128) {
    CirclePrepaidRefunded {
        id,
        member: member.clone(),
        amount,
    }
    .publish(env);
}

/// Emit a `refund` event (#26) for a single deposit/contribution returned to
/// `member`.
pub fn refund(env: &Env, id: u32, member: &Address, amount: i128) {
    CircleRefund {
        id,
        member: member.clone(),
        amount,
    }
    .publish(env);
}

pub fn slash(env: &Env, id: u32, member: &Address, amount: i128) {
    CircleSlash {
        id,
        member: member.clone(),
        amount,
    }
    .publish(env);
}

pub fn defaulted(env: &Env, id: u32, member: &Address) {
    CircleDefaulted {
        id,
        member: member.clone(),
    }
    .publish(env);
}

/// Emitted when `settle_cycle` exits a member who reached the circle's
/// `max_misses`, with the deposit returned to them. Distinct from the
/// creator's `remove` and from `default`.
pub fn exited(env: &Env, id: u32, member: &Address, refund: i128) {
    CircleExited {
        id,
        member: member.clone(),
        refund,
    }
    .publish(env);
}

pub fn payout(env: &Env, id: u32, recipient: &Address, amount: i128, cycle: u32, fee: i128) {
    CirclePayout {
        id,
        recipient: recipient.clone(),
        amount,
        cycle,
        fee,
    }
    .publish(env);
}

pub fn swap_pos(env: &Env, id: u32, a: &Address, b: &Address) {
    CircleSwapPos {
        id,
        a: a.clone(),
        b: b.clone(),
    }
    .publish(env);
}

pub fn complete(env: &Env, id: u32) {
    CircleComplete { id }.publish(env);
}

pub fn cancel(env: &Env, id: u32) {
    CircleCancel { id }.publish(env);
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
    CircleSettle {
        id,
        cycle,
        payers: payers.clone(),
        slashed_total,
        recipient,
    }
    .publish(env);
}

pub fn keeper_reward(env: &Env, id: u32, keeper: &Address, amount: i128) {
    CircleKeeperReward {
        id,
        keeper: keeper.clone(),
        amount,
    }
    .publish(env);
}

pub fn order_set(env: &Env, id: u32) {
    CircleOrderSet { id }.publish(env);
}

/// Emitted when the admin allows or removes an anchor (#341).
pub fn anchor_set(env: &Env, anchor: &Address, allowed: bool) {
    CircleAnchorSet {
        anchor: anchor.clone(),
        allowed,
    }
    .publish(env);
}

/// Emitted when an anchor opens a pending deposit for a member (#341).
pub fn anchor_open(
    env: &Env,
    id: u32,
    anchor: &Address,
    member: &Address,
    deposit_ref: &BytesN<32>,
    expires_at: u64,
) {
    CircleAnchorOpen {
        id,
        anchor: anchor.clone(),
        member: member.clone(),
        deposit_ref: deposit_ref.clone(),
        expires_at,
    }
    .publish(env);
}

/// Emitted when an anchor confirms a deposit and the member is credited (#341).
/// The usual `contrib` and `contrib_for` events are emitted too.
pub fn anchor_confirmed(
    env: &Env,
    id: u32,
    anchor: &Address,
    member: &Address,
    deposit_ref: &BytesN<32>,
    amount: i128,
) {
    CircleAnchorConfirmed {
        id,
        anchor: anchor.clone(),
        member: member.clone(),
        deposit_ref: deposit_ref.clone(),
        amount,
    }
    .publish(env);
}

/// Emitted when a pending anchor deposit is expired after its timeout (#341).
pub fn anchor_expired(
    env: &Env,
    id: u32,
    anchor: &Address,
    member: &Address,
    deposit_ref: &BytesN<32>,
) {
    CircleAnchorExpired {
        id,
        anchor: anchor.clone(),
        member: member.clone(),
        deposit_ref: deposit_ref.clone(),
    }
    .publish(env);
}

/// Emitted when the admin adds (`allowed = true`) or removes
/// (`allowed = false`) a token from the allow-list (#260).
pub fn token_allowed(env: &Env, token: &Address, allowed: bool) {
    CircleTokenAllowed {
        token: token.clone(),
        allowed,
    }
    .publish(env);
}

/// Emitted when the admin enables or disables allow-list enforcement (#260).
pub fn allowlist_set(env: &Env, enabled: bool) {
    CircleAllowlistSet { enabled }.publish(env);
}

/// Emitted when the admin sets the flat per-circle creation fee (#217),
/// with the fee amount, the token it is charged in, and the recipient it
/// is forwarded to on each `create_circle`.
pub fn fee_updated(env: &Env, fee: i128, token: &Address, fee_recipient: &Address) {
    CircleFeeUpdated {
        fee,
        token: token.clone(),
        fee_recipient: fee_recipient.clone(),
    }
    .publish(env);
}

/// Emitted when the creator cancels an `Open` (not yet full) circle (#223),
/// alongside `cancel`: how many members actually had a deposit refunded
/// (`refunded_count`, members with a zero deposit are not counted) versus
/// the total members in the circle at cancellation (`total_members`, which
/// is below `size` for every `Open` circle). Lets an indexer reconcile
/// partial-circle refunds without re-reading member state.
pub fn cancel_partial(env: &Env, id: u32, refunded_count: u32, total_members: u32) {
    CircleCancelPartial {
        id,
        refunded_count,
        total_members,
    }
    .publish(env);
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
    CircleCycleSkipped {
        id,
        cycle,
        carried_pot,
        skipped_recipient: skipped_recipient.clone(),
    }
    .publish(env);
}

/// Emitted when the admin resets the cumulative fee counter, with the
/// recipient fees are streamed to and the total that was acknowledged (#261).
pub fn fees_withdrawn(env: &Env, recipient: &Address, amount: i128) {
    CircleFeesWithdrawn {
        recipient: recipient.clone(),
        amount,
    }
    .publish(env);
}

/// Emitted when the admin resumes a stalled circle after the time-lock (#273).
pub fn resume(env: &Env, id: u32, admin: &Address) {
    CircleResumed {
        id,
        admin: admin.clone(),
    }
    .publish(env);
}

/// Emitted when the admin stalls an active circle after a full default (#268).
pub fn stalled(env: &Env, id: u32, admin: &Address) {
    CircleStalled {
        id,
        admin: admin.clone(),
    }
    .publish(env);
}

/// Emitted when a fraction of a recipient's payout is sent to their referrer
/// at settlement (#272).
pub fn referral(env: &Env, id: u32, referrer: &Address, amount: i128) {
    CircleReferral {
        id,
        referrer: referrer.clone(),
        amount,
    }
    .publish(env);
}

/// Emitted when a member transfers their membership to another address (#270).
pub fn transfer_member(env: &Env, id: u32, old_member: &Address, new_member: &Address) {
    CircleMemberTransferred {
        id,
        old_member: old_member.clone(),
        new_member: new_member.clone(),
    }
    .publish(env);
}

/// Emitted when an approved delegate contributes on a member's behalf (#274).
pub fn delegate_contrib(env: &Env, id: u32, payer: &Address, on_behalf_of: &Address, cycle: u32) {
    CircleDelegateContribution {
        id,
        payer: payer.clone(),
        on_behalf_of: on_behalf_of.clone(),
        cycle,
    }
    .publish(env);
}

/// Emitted when a member calls `dispute_settlement` within the dispute window (#357).
pub fn disputed(env: &Env, id: u32, cycle: u32, disputer: &Address) {
    CircleDisputed {
        id,
        cycle,
        disputer: disputer.clone(),
    }
    .publish(env);
}

/// Emitted when a completed circle automatically creates its successor (#355).
pub fn recurred(env: &Env, previous_id: u32, new_id: u32) {
    CircleRecurred {
        previous_id,
        new_id,
    }
    .publish(env);
}

/// Emit the periodic metrics snapshot (#345).
pub fn metrics(
    env: &Env,
    token: &Address,
    active_circles: u32,
    total_circles: u32,
    settlements: u64,
    total_locked: i128,
) {
    CircleMetrics {
        token: token.clone(),
        active_circles,
        total_circles,
        settlements,
        total_locked,
    }
    .publish(env);
}

/// Emitted when a member opts out of a circle's auto-renewal (#356).
pub fn renewal_opt_out(env: &Env, id: u32, member: &Address) {
    CircleRenewalOptOut {
        id,
        member: member.clone(),
    }
    .publish(env);
}

/// Emitted when the admin replaces the contract Wasm (#30). `new_wasm_hash`
/// is the hash installed with `env.deployer().update_current_contract_wasm`.
pub fn upgrade(env: &Env, new_wasm_hash: &BytesN<32>) {
    CircleUpgrade {
        new_wasm_hash: new_wasm_hash.clone(),
    }
    .publish(env);
}

/// Emitted when the current admin proposes a new admin (#32). The proposal
/// takes effect only after `accept_admin` is called by `new_admin`.
pub fn admin_proposed(env: &Env, new_admin: &Address) {
    CircleAdminProposed {
        new_admin: new_admin.clone(),
    }
    .publish(env);
}

/// Emitted when the proposed admin accepts the transfer and becomes the
/// stored admin (#32).
pub fn admin_accepted(env: &Env, new_admin: &Address) {
    CircleAdminAccepted {
        new_admin: new_admin.clone(),
    }
    .publish(env);
}
