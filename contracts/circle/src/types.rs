use soroban_sdk::{contracttype, Address, Bytes, BytesN};

/// Common payout intervals, resolved to seconds when a circle is created.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PayoutSchedule {
    Weekly,
    Biweekly,
    Monthly,
    Custom(u64),
}

/// Slash fraction applied to successive missed contributions.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PenaltyEscalation {
    pub base_bps: u32,
    pub step_bps: u32,
    pub cap_bps: u32,
}

/// Early contribution reward configuration for a circle.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EarlyBonus {
    /// Reward window cutoff as a percentage of the cycle period (1–100).
    pub deadline_percent: u32,
    /// Bonus as a fraction of the member's contribution (1–10,000 bps).
    pub bonus_bps: u32,
}

/// Admin-managed named set of circle creation parameters.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CircleTemplate {
    pub name: Bytes,
    pub params: CircleParams,
}

#[contracttype]
#[derive(Clone)]
pub struct GlobalConfig {
    pub admin: Address,
    pub reputation: Address,
    pub open_circle_cap: u32,
    /// Fee in basis points (hundredths of a percent). 0 = no fee.
    pub fee_bps: u32,
    /// Recipient of the protocol fee. Only meaningful when fee_bps > 0.
    pub fee_recipient: Address,
    /// Fraction of a member's payout sent to their referrer, in basis points.
    /// 0 = referral program disabled.
    pub referral_bps: u32,
    /// Smallest `contribution` `create_circle` accepts, raw token units.
    /// 0 = no floor (the initialization default). Set by the admin with
    /// `set_min_contribution`.
    pub min_contribution: i128,
    /// Flat protocol fee charged to the creator on every `create_circle`,
    /// in raw units of `creation_fee_token` (#217). 0 = no fee (the
    /// initialization default): creation transfers nothing. Set by the
    /// admin with `set_creation_fee`.
    pub creation_fee: i128,
    /// Token the flat `creation_fee` is denominated in (#217). `None`
    /// until the admin configures a fee with `set_creation_fee`; only
    /// meaningful while `creation_fee > 0`.
    pub creation_fee_token: Option<Address>,
}

/// The lifecycle state of a circle.
///
/// ## State machine
///
/// ```text
///              join() fills size
///   Open  ───────────────────────►  Active
///     │                               │
///     │  cancel()                     │  settle_cycle() (all cycles done)
///     │  (by creator while Open)      ▼
///     └──────────────────────────►  Completed
///                                     ▲
///                              Active │  cancel()
///                                     │  (by creator while Active,
///                                     │   or last member defaults)
///                              Cancelled
/// ```
///
/// Valid transitions and the entry points that trigger them:
///
/// | From | To | Entry point |
/// |------|-----|------------|
/// | `Open` | `Active` | `join` — when the last required member joins |
/// | `Open` | `Cancelled` | `cancel` — creator cancels before activation |
/// | `Active` | `Completed` | `settle_cycle` — all cycles settled |
/// | `Active` | `Stalled` | `settle_cycle` — full-default: every remaining member defaulted in one cycle |
/// | `Stalled` | `Active` | `resume_circle` — admin override after 24 h time-lock |
/// | `Active` | `Cancelled` | `cancel` — creator cancels; or the final `settle_cycle` leaves no eligible recipient |
///
/// Once in `Completed` or `Cancelled` the circle is terminal; no further
/// state changes are possible.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CircleStatus {
    /// Circle created, waiting for members to join. Deposit is held.
    Open,
    /// All seats filled; contributions and settlements are live.
    Active,
    /// Every seat has been settled (received or forfeited). Deposits returned.
    Completed,
    /// Creator cancelled before activation. Deposits refunded.
    Cancelled,
    /// Every remaining active member defaulted in a single cycle. The circle
    /// is paused until an admin calls `resume_circle` after the 24 h time-lock.
    Stalled,
}

#[contracttype]
#[derive(Clone)]
pub struct Circle {
    pub creator: Address,
    /// SAC token address (USDC in production).
    pub token: Address,
    /// Per member per cycle, raw token units. > 0.
    pub contribution: i128,
    /// Flat security bond escrowed at join. >= 0. Deliberately does NOT fully
    /// collateralize a member — it prices default; reputation makes repeat
    /// defaulting visible. Do not "fix" by requiring deposit >= size*contribution.
    pub deposit: i128,
    /// Number of members required to activate. >= 2.
    pub size: u32,
    /// Seconds per cycle. >= [`MIN_PERIOD_SECS`](crate::MIN_PERIOD_SECS).
    pub period_secs: u64,
    /// Additional time after a cycle deadline before unpaid members may be slashed.
    pub grace_secs: u64,
    pub status: CircleStatus,
    /// Ledger timestamp at activation; 0 while Open.
    pub started_at: u64,
    /// 0-based.
    pub current_cycle: u32,
    /// Sum of every slash taken from members' deposits by `settle_cycle`,
    /// raw token units. 0 until the first missed contribution.
    pub slashed_total: i128,
    /// Ledger timestamp at completion or cancellation; 0 while Open or Active.
    pub ended_at: u64,
    /// Optional IPFS/metadata hash for the circle. Set at creation; immutable.
    pub meta: Option<BytesN<32>>,
    /// Scheduled activation timestamp. When non-zero the circle activates at
    /// max(join_timestamp, start_at) instead of immediately on the last join.
    pub start_at: u64,
    /// When true, `contribute` triggers settlement automatically once every
    /// active member has paid for the current cycle.
    pub auto_settle: bool,
    /// When true, the members list is Fisher-Yates shuffled at activation,
    /// randomising the initial payout order.
    pub randomize_order: bool,
    /// Fraction of the slashed amount paid to the settlement caller as a
    /// keeper incentive, expressed in basis points (100 = 1 %). 0 disables.
    pub keeper_reward_bps: u32,
    /// Missed cycles after which a member is exited from the circle by
    /// `settle_cycle`, with what is left of their deposit returned. 0 means
    /// no limit: a member stays until their deposit can no longer cover a
    /// miss, then defaults.
    pub max_misses: u32,
    /// Minimum reputation score (0–100) a member must have to `join`. `None`
    /// imposes no gate, so anyone may join. Checked against the `reputation`
    /// contract's `get_score` at join time (#263).
    pub min_score: Option<u32>,
    /// Maximum number of recorded defaults (`reputation.defaulted`) a member
    /// may have to `join`. `None` imposes no gate, so anyone may join — the
    /// base layer stays open (#39). `Some(0)` refuses any address with a
    /// prior default. Checked against the `reputation` contract's
    /// `get_reputation` at join time; the creator is never checked.
    pub max_defaults: Option<u32>,
    /// Human-readable UTF-8 name, limited to 64 bytes.
    pub name: Bytes,
    /// Optional human-readable UTF-8 description, limited to 256 bytes.
    pub description: Option<Bytes>,
    /// Whether joining requires a valid invite code.
    pub invite_only: bool,
    /// SHA-256 hash of the current invite code, when one has been set.
    pub invite_hash: Option<BytesN<32>>,
    /// Contributions already escrowed for cycles the admin skipped with
    /// `force_skip_cycle` (#224), raw token units. Added to the next
    /// settled cycle's pot so skipping a payout does not strand funds or
    /// lose member contributions. 0 unless a cycle was skipped.
    pub carried_pot: i128,
    /// Last ledger timestamp (inclusive) at which the circle accepts joins
    /// (#35). After it, anyone may `expire` a circle that is still `Open`.
    /// `None` = no deadline. Set at creation through `CircleParams`.
    pub join_deadline: Option<u64>,
    /// Cached full pot size for a cycle with no defaults. Updated on default.
    pub pot_per_cycle: i128,
    /// Ledger timestamp when the circle entered `Stalled` status due to a
    /// full-default event. `None` while the circle has never stalled.
    pub full_default_at: Option<u64>,
    /// Optional parent circle id linking this child to a group circle.
    /// `None` for standalone circles.
    pub parent_circle_id: Option<u32>,
    /// Seconds after `settle_cycle` during which any member may call
    /// `dispute_settlement`. 0 disables the dispute window entirely.
    pub dispute_window_secs: u64,
    /// Fraction of a missed contribution taken from the member's deposit at
    /// settlement, in basis points (#228). 10 000 = the whole contribution,
    /// which is the default and the behaviour before this field existed;
    /// 5 000 = half; 0 = no slash at all. Capped at
    /// [`MAX_SLASH_BPS`](crate::MAX_SLASH_BPS).
    pub slash_bps: u32,
    /// How long after receiving the pot a member must stay in the circle
    /// before they may `leave`, in seconds (#227). 0 = no lock. See
    /// [`MemberState::received_at`].
    pub post_payout_lock_secs: u64,
}

/// Arguments to `create_circle` other than the creator. Same rules as the
/// matching [`Circle`] fields; new circle settings are added here.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CircleParams {
    pub token: Address,
    pub contribution: i128,
    pub deposit: i128,
    pub size: u32,
    pub period_secs: u64,
    /// See [`Circle::max_misses`]. 0 = no limit.
    pub max_misses: u32,
    /// Minimum reputation score (0–100) required to join; `None` = open to all.
    /// See [`Circle::min_score`] (#263).
    pub min_score: Option<u32>,
    /// Maximum recorded defaults required to join; `None` = open to all.
    /// See [`Circle::max_defaults`] (#39).
    pub max_defaults: Option<u32>,
    /// Human-readable UTF-8 name, limited to 64 bytes.
    pub name: Bytes,
    /// Optional human-readable UTF-8 description, limited to 256 bytes.
    pub description: Option<Bytes>,
    /// When true, joining requires an invite code set by the creator.
    pub invite_only: bool,
    /// See [`Circle::join_deadline`] (#35). Must be in the future. `None` = no
    /// deadline.
    pub join_deadline: Option<u64>,
    /// See [`Circle::slash_bps`]. 10 000 = slash the full missed
    /// contribution (#228).
    pub slash_bps: u32,
    /// See [`Circle::post_payout_lock_secs`]. 0 = no lock (#227).
    pub post_payout_lock_secs: u64,
}

/// Where an anchor deposit stands (#341).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AnchorDepositStatus {
    /// Opened by the anchor and waiting for the fiat side to complete.
    Pending,
    /// The anchor confirmed it and the member was credited.
    Confirmed,
    /// The timeout passed without a confirmation; it can no longer be confirmed.
    Expired,
}

/// A contribution an anchor has promised to fund once a member's fiat deposit
/// (SEP-24 or SEP-31) completes off-chain (#341). The contract holds no funds
/// for it while it is pending: the tokens are pulled from the anchor on
/// confirmation, so a deposit that times out needs no refund.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnchorDeposit {
    pub anchor: Address,
    pub circle_id: u32,
    /// The member the contribution will be credited to.
    pub member: Address,
    /// The circle's contribution when the deposit was opened.
    pub amount: i128,
    pub opened_at: u64,
    /// The last second the anchor may confirm (inclusive).
    pub expires_at: u64,
    pub status: AnchorDepositStatus,
}

/// Extended settings for creating an auto-renewable circle.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecurringCircleParams {
    pub circle: CircleParams,
    pub grace_secs: u64,
    pub meta: Option<BytesN<32>>,
    pub start_at: u64,
    pub auto_settle: bool,
    pub randomize_order: bool,
    pub keeper_reward_bps: u32,
    pub auto_renew: bool,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberState {
    pub deposit_remaining: i128,
    pub received: bool,
    pub defaulted: bool,
    /// Cycles this member has failed to contribute to by settlement.
    pub misses: u32,
    /// Set when the member reached the circle's `max_misses` and was exited
    /// by `settle_cycle`. An exited member is out of the rotation like a
    /// defaulted one, but had what was left of their deposit returned.
    pub exited: bool,
    /// Future cycles after the current one whose contribution this member
    /// has already escrowed via `prepay_contribution` (#41). One prepaid
    /// cycle is consumed when its cycle becomes current (the member then
    /// counts as paid for it, exactly as if they had called `contribute`
    /// in that cycle's window), so between cycles this only ever counts
    /// cycles strictly after `current_cycle` — plus, transiently inside
    /// `prepay_contribution` itself, the current cycle before it is marked
    /// paid. Escrow held for a circle is therefore the sum of
    /// `deposit_remaining` plus `prepaid_cycles * contribution` over its
    /// members, plus contributions already collected for the unsettled
    /// current cycle. Whatever is left when a circle completes early is
    /// refunded at completion.
    pub prepaid_cycles: u32,
    /// Optional referrer address stored at join time for referral payouts.
    pub referrer: Option<Address>,
    /// Ledger timestamp when this member's turn was consumed — when they
    /// were paid the pot, or when `force_skip_cycle` forfeited their turn
    /// (#227). 0 while `received` is false. The circle's
    /// `post_payout_lock_secs` is measured from here.
    pub received_at: u64,
}

/// Mirror of the `reputation` contract's `Reputation` record, returned by
/// its `get_reputation` view. Duplicated here because `circle` talks to
/// `reputation` through a minimal client interface (see `ReputationIface`
/// in `lib.rs`) rather than depending on that crate; the fields, order and
/// types must match exactly for the cross-contract call to decode (#39).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReputationRecord {
    pub completed: u32,
    pub defaulted: u32,
    pub last_completed_at: Option<u64>,
    pub last_defaulted_at: Option<u64>,
}

impl MemberState {
    /// State of a member who has just joined with `deposit` escrowed.
    pub fn new(deposit: i128) -> Self {
        Self {
            deposit_remaining: deposit,
            received: false,
            defaulted: false,
            misses: 0,
            exited: false,
            prepaid_cycles: 0,
            referrer: None,
            received_at: 0,
        }
    }

    /// State of a member who joined with `deposit` escrowed and a `referrer`
    /// recorded for referral payouts (#272).
    pub fn new_with_referrer(deposit: i128, referrer: Address) -> Self {
        Self {
            deposit_remaining: deposit,
            received: false,
            defaulted: false,
            misses: 0,
            exited: false,
            prepaid_cycles: 0,
            referrer: Some(referrer),
            received_at: 0,
        }
    }

    /// Still in the rotation: neither defaulted nor exited. Only active
    /// members contribute, are slashed, or receive the pot.
    pub fn is_active(&self) -> bool {
        !self.defaulted && !self.exited
    }
}

/// Lifetime statistics for a member address, indexed per address so the
/// view is O(1). Updated on join, default, and circle completion.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberStats {
    /// Total circles this address has ever joined (including as creator).
    pub circles_joined: u32,
    /// Circles that completed normally while this member was active (not defaulted).
    pub circles_completed: u32,
    /// Circles where this member was marked defaulted.
    pub circles_defaulted: u32,
}
