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

/// Lifecycle state of a circle.
///
/// ```text
/// ┌──────┐  last member joins   ┌────────┐
/// │ Open │ ───────────────────► │ Active │
/// └──────┘                      └────────┘
///    │                               │
///    │ creator cancels               │ all members received
///    │ (before activation)           │ (or defaulted / exited)
///    ▼                               ▼
/// ┌───────────┐              ┌───────────┐
/// │ Cancelled │              │ Completed │
/// └───────────┘              └───────────┘
/// ```
///
/// Terminal states: `Completed` and `Cancelled`. An `Active` circle that
/// reaches `Completed` has run all its cycles; deposits are returned and
/// reputation is updated for each member.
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
    /// Contributions already escrowed for cycles the admin skipped with
    /// `force_skip_cycle` (#224), raw token units. Added to the next
    /// settled cycle's pot so skipping a payout does not strand funds or
    /// lose member contributions. 0 unless a cycle was skipped.
    pub carried_pot: i128,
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
        }
    }

    /// Still in the rotation: neither defaulted nor exited. Only active
    /// members contribute, are slashed, or receive the pot.
    pub fn is_active(&self) -> bool {
        !self.defaulted && !self.exited
    }
}
