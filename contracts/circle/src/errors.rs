use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    NotFound = 3,
    BadStatus = 4,
    AlreadyMember = 5,
    NotMember = 6,
    CircleFull = 7,
    AlreadyPaid = 8,
    Defaulted = 9,
    NotDue = 10,
    IsCreator = 11,
    BadParams = 12,
    NotCreator = 13,
    OpenCircleCapExceeded = 14,
    /// Contribution attempted before the circle's scheduled start time.
    NotStarted = 15,
    /// swap_positions called on a member who has already received or defaulted.
    CannotSwap = 16,
    /// set_fee called with fee_bps above MAX_FEE_BPS.
    FeeTooHigh = 17,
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
}
