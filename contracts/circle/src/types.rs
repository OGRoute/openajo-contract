use soroban_sdk::{contracttype, Address, BytesN};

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
    /// bool contributed for (circle, cycle, address) — temporary storage.
    Paid(u32, u32, Address),
    /// u32 count of Open circles for a creator — persistent storage.
    OpenCircles(Address),
    /// Vec<Address> custom payout order set by creator — persistent storage.
    PayoutOrder(u32),
    /// bool re-entrancy guard for settle_cycle — instance storage.
    Settling(u32),
    /// bool: delegate (Address) is approved to contribute on behalf of member (Address) in circle (u32).
    DelegateApproval(u32, Address, Address),
    /// MemberStats by address — persistent storage.
    MemberStats(Address),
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
    Open,
    Active,
    Completed,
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
    /// Cached full pot size for a cycle with no defaults. Updated on default.
    pub pot_per_cycle: i128,
    /// Ledger timestamp when the circle entered `Stalled` status due to a
    /// full-default event. `None` while the circle has never stalled.
    pub full_default_at: Option<u64>,
    /// Optional parent circle id linking this child to a group circle.
    /// `None` for standalone circles.
    pub parent_circle_id: Option<u32>,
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
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberState {
    pub deposit_remaining: i128,
    pub received: bool,
    pub defaulted: bool,
    /// Optional referrer address stored at join time for referral payouts.
    pub referrer: Option<Address>,
}

impl MemberState {
    /// State of a member who has just joined with `deposit` escrowed.
    pub fn new(deposit: i128) -> Self {
        Self {
            deposit_remaining: deposit,
            received: false,
            defaulted: false,
            referrer: None,
        }
    }

    pub fn new_with_referrer(deposit: i128, referrer: Address) -> Self {
        Self {
            deposit_remaining: deposit,
            received: false,
            defaulted: false,
            referrer: Some(referrer),
        }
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
