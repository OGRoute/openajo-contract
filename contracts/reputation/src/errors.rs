use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    /// Raised by `set_reporter`, `correct` and `get_admin` before `initialize`.
    NotInitialized = 1,
    /// Raised by `initialize` when it has already been called.
    AlreadyInitialized = 2,
    /// Raised by `set_reporter` when the `admin` argument is not the stored admin.
    NotAdmin = 3,
    /// Raised by `report_completion` and `report_default` when `reporter` is not on the allow-list.
    NotReporter = 4,
    /// Raised by `get_reputations` when given more than `MAX_BATCH` (50) members.
    BatchTooLarge = 5,
    /// Raised by `set_reporter` when `reporter` is a plain account instead of a contract.
    NotContractAddress = 6,
    InvalidDecay = 7,
    InvalidAmount = 8,
    StakingDisabled = 9,
    StakeConfigured = 10,
    StakeLocked = 11,
    InvalidAttestation = 12,
    AttestationExpired = 13,
    AttestorKeyNotSet = 14,
    InvalidAttestationTtl = 15,
    InvalidTierThresholds = 16,
    SameCoMember = 17,
    SocialGraphOverflow = 18,
    SocialGraphIncomplete = 19,
}
