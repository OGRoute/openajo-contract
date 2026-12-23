use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    /// Raised by the `create_circle*` functions, `set_open_circle_cap`, `set_fee` and `get_config` before `initialize`.
    NotInitialized = 1,
    /// Raised by `initialize` when it has already been called.
    AlreadyInitialized = 2,
    /// Raised by functions taking a `circle_id` for an unknown id, except views that explicitly return false or an empty result.
    NotFound = 3,
    /// Raised by open-only lifecycle and metadata actions, and by active-only actions when the circle has the wrong status.
    BadStatus = 4,
    /// Raised by `join` when the address is already in the circle.
    AlreadyMember = 5,
    /// Raised by `leave`, `remove_member`, `contribute`, `swap_positions`, `get_member` and `payout_position` for a non-member.
    NotMember = 6,
    /// Raised by `join` when the circle has `size` members; a full circle is already Active, so `BadStatus` comes first.
    CircleFull = 7,
    /// Raised by `contribute` when the member has already paid for the current cycle.
    AlreadyPaid = 8,
    /// Raised by `contribute` and `payout_position` when the member has defaulted.
    Defaulted = 9,
    /// Raised by `settle_cycle` when an active member has not paid and the deadline plus `grace_secs` has not passed.
    NotDue = 10,
    /// Raised by `leave` and `remove_member` when the member is the creator, who must `cancel` instead.
    IsCreator = 11,
    /// Raised by create/update actions for invalid parameters, including invalid UTF-8 or oversized circle metadata.
    BadParams = 12,
    /// Raised by `remove_member`, `cancel` and `set_payout_order` when the `creator` argument is not the circle's creator.
    NotCreator = 13,
    /// Raised by the `create_circle*` functions when the creator already has `open_circle_cap` Open circles.
    OpenCircleCapExceeded = 14,
    /// Raised by `contribute` before the circle's scheduled start time.
    NotStarted = 15,
    /// Raised by `swap_positions` when either member has already received the pot or defaulted.
    CannotSwap = 16,
    /// Raised by `set_fee` when `fee_bps` is above `MAX_FEE_BPS`.
    FeeTooHigh = 17,
    /// Raised by `set_payout_order` when `order` does not list every member exactly once.
    BadOrder = 18,
    /// The member was exited after reaching the circle's `max_misses`.
    Exited = 19,
    /// settle_cycle called re-entrantly (e.g. via a token callback).
    Reentrant = 20,
    /// join attempted on a circle whose `min_score` gate exceeds the joiner's
    /// reputation score (#263).
    ScoreTooLow = 21,
    /// create_circle attempted with a token that is not on the allow-list while
    /// the allow-list is enabled (#260).
    TokenNotAllowed = 22,
    /// join attempted without a valid invite code for an invite-only circle.
    Unauthorized = 23,
    /// `join` attempted by an address the creator has not invited (via
    /// `invite`) to an invite-only circle that has no invite code set (#38).
    /// When an invite code hash *is* set, a missing or wrong code raises
    /// `Unauthorized` instead, preserving the code-based flow.
    NotInvited = 24,
    /// `join` attempted by an address whose recorded defaults exceed the
    /// circle's optional `max_defaults` gate (#39).
    TooManyDefaults = 25,
    /// Raised by the `create_circle*` functions, `join`, `join_circle`,
    /// `contribute`, `contribute_for` and `prepay_contribution` while the admin
    /// has the contract paused (#34).
    Paused = 26,
    /// Raised by `join` and `join_circle` after the circle's `join_deadline`
    /// has passed; the circle can only be left, cancelled or expired (#35).
    JoinClosed = 27,
    /// Raised by admin-only functions taking an `admin` argument (`upgrade`,
    /// `propose_admin`) when it does not match the stored admin (#30, #32).
    NotAdmin = 28,
    /// Raised by `accept_admin` when there is no pending admin or when the
    /// caller is not the proposed admin (#32).
    NotPendingAdmin = 29,
}
