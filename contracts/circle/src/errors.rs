use soroban_sdk::{contracterror, log, panic_with_error, Address, Env, Symbol};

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
    /// An amount or timestamp computed from caller-supplied values would not
    /// fit its type, for example `contribution * cycles` in
    /// `prepay_contribution`, or a cycle deadline for an enormous period.
    Overflow = 28,
    /// `receive_transfer` was given a token other than the circle's (#342).
    WrongToken = 29,
    /// `receive_transfer` was given an amount other than the circle's
    /// contribution (#342).
    WrongAmount = 30,
    /// An anchor deposit call from an address that is not an allow-listed
    /// anchor, or from a different anchor than the one that opened the deposit (#341).
    NotAnchor = 31,
    /// `open_anchor_deposit` with a reference that is already in use (#341).
    AnchorDepositExists = 32,
    /// No anchor deposit with this reference (#341).
    AnchorDepositNotFound = 33,
    /// The anchor deposit is no longer pending: already confirmed or expired (#341).
    AnchorDepositClosed = 34,
    /// `confirm_anchor_deposit` after the deposit's timeout (#341).
    AnchorDepositExpired = 35,
    /// `expire_anchor_deposit` before the deposit's timeout has passed (#341).
    AnchorDepositNotExpired = 36,
    /// Raised by admin-only functions taking an `admin` argument (`upgrade`,
    /// `propose_admin`) when it does not match the stored admin (#30, #32).
    NotAdmin = 37,
    /// Raised by `accept_admin` when there is no pending admin or when the
    /// caller is not the proposed admin (#32).
    NotPendingAdmin = 38,
    /// The global circle counter would overflow `u32` on the next
    /// `create_circle` (#353).
    CircleCountOverflow = 39,
    /// The configured early bonus pool cannot cover a reward (#359).
    BonusPoolInsufficient = 40,
    /// `dispute_settlement` after the dispute window has closed, or on a circle
    /// with no window (#357).
    DisputeWindowClosed = 41,
    /// `dispute_settlement` by a non-member, on a cycle not yet settled, or one
    /// already disputed (#357).
    AlreadyDisputed = 42,
    /// `resume_circle` called before the recovery time-lock has elapsed (#273).
    TimeLockActive = 43,
    /// `contribute_for_delegate` called by an address without a prior
    /// `approve_delegate` approval from the member it pays for (#274).
    NotDelegate = 44,
}

impl Error {
    /// Every variant, in code order. A test fails if a variant is missing here,
    /// so this is the list the code table and the SDK are checked against.
    pub const ALL: [Error; 44] = [
        Error::NotInitialized,
        Error::AlreadyInitialized,
        Error::NotFound,
        Error::BadStatus,
        Error::AlreadyMember,
        Error::NotMember,
        Error::CircleFull,
        Error::AlreadyPaid,
        Error::Defaulted,
        Error::NotDue,
        Error::IsCreator,
        Error::BadParams,
        Error::NotCreator,
        Error::OpenCircleCapExceeded,
        Error::NotStarted,
        Error::CannotSwap,
        Error::FeeTooHigh,
        Error::BadOrder,
        Error::Exited,
        Error::Reentrant,
        Error::ScoreTooLow,
        Error::TokenNotAllowed,
        Error::Unauthorized,
        Error::NotInvited,
        Error::TooManyDefaults,
        Error::Paused,
        Error::JoinClosed,
        Error::Overflow,
        Error::WrongToken,
        Error::WrongAmount,
        Error::NotAnchor,
        Error::AnchorDepositExists,
        Error::AnchorDepositNotFound,
        Error::AnchorDepositClosed,
        Error::AnchorDepositExpired,
        Error::AnchorDepositNotExpired,
        Error::NotAdmin,
        Error::NotPendingAdmin,
        Error::CircleCountOverflow,
        Error::BonusPoolInsufficient,
        Error::DisputeWindowClosed,
        Error::AlreadyDisputed,
        Error::TimeLockActive,
        Error::NotDelegate,
    ];

    /// The numeric code a failed call reports as `Error(Contract, #code)`.
    pub const fn code(self) -> u32 {
        self as u32
    }

    /// The error with this code, if there is one.
    pub fn from_code(code: u32) -> Option<Error> {
        Self::ALL.into_iter().find(|e| e.code() == code)
    }

    /// A short, human-readable explanation, for logs, monitoring and SDKs.
    /// Branch on the code, not on this text: the wording may improve.
    pub const fn message(self) -> &'static str {
        match self {
            Error::NotInitialized => "the contract has not been initialized",
            Error::AlreadyInitialized => "the contract is already initialized",
            Error::NotFound => "no circle with this id",
            Error::BadStatus => "the circle is not in the right state for this action",
            Error::AlreadyMember => "the address is already a member of this circle",
            Error::NotMember => "the address is not a member of this circle",
            Error::CircleFull => "the circle already has all of its members",
            Error::AlreadyPaid => "the member has already paid this cycle",
            Error::Defaulted => "the member has defaulted",
            Error::NotDue => "the cycle is not yet due for settlement",
            Error::IsCreator => "the creator cannot do this; cancel the circle instead",
            Error::BadParams => "a parameter is invalid",
            Error::NotCreator => "only the circle's creator can do this",
            Error::OpenCircleCapExceeded => "the creator has too many open circles",
            Error::NotStarted => "the circle has not started yet",
            Error::CannotSwap => "these members cannot swap positions",
            Error::FeeTooHigh => "the fee is above the maximum",
            Error::BadOrder => "the payout order must list every member exactly once",
            Error::Exited => "the member was exited after too many misses",
            Error::Reentrant => "settlement was re-entered",
            Error::ScoreTooLow => "the reputation score is below the circle's minimum",
            Error::TokenNotAllowed => "this token is not on the allow-list",
            Error::Unauthorized => "a missing or incorrect invite code",
            Error::NotInvited => "the address has not been invited",
            Error::TooManyDefaults => "the address has too many recorded defaults",
            Error::Paused => "the contract is paused",
            Error::JoinClosed => "the join deadline has passed",
            Error::Overflow => "an amount or time would overflow",
            Error::WrongToken => "the token is not the circle's token",
            Error::WrongAmount => "the amount is not the circle's contribution",
            Error::NotAnchor => "the caller is not the anchor for this deposit",
            Error::AnchorDepositExists => "an anchor deposit with this reference already exists",
            Error::AnchorDepositNotFound => "no anchor deposit with this reference",
            Error::AnchorDepositClosed => "the anchor deposit is no longer pending",
            Error::AnchorDepositExpired => "the anchor deposit has timed out",
            Error::AnchorDepositNotExpired => "the anchor deposit has not timed out yet",
            Error::NotAdmin => "the admin argument does not match the stored admin",
            Error::NotPendingAdmin => {
                "there is no pending admin, or the caller is not the proposed admin"
            }
            Error::CircleCountOverflow => "the global circle counter would overflow",
            Error::BonusPoolInsufficient => "the early bonus pool cannot cover a reward",
            Error::DisputeWindowClosed => "the dispute window has closed",
            Error::AlreadyDisputed => "the settlement cannot be disputed",
            Error::TimeLockActive => "the recovery time-lock has not elapsed",
            Error::NotDelegate => "the caller is not an approved delegate for this member",
        }
    }
}

/// Raises `error`, after writing where it happened and for whom to the
/// diagnostic log.
///
/// A Soroban error is only a number, so the number alone cannot say *which*
/// circle or member a failure was about. This records the function (`site`), the
/// circle and the address involved, plus the error's message, as a diagnostic
/// event, and then fails with exactly the same `Error` as before. The log is
/// compiled out of the release build (it costs no wasm size and changes no
/// behaviour); build with `--profile release-with-logs`, or run the tests, to
/// see it. See docs/building/build-and-test.md.
pub fn fail(
    env: &Env,
    error: Error,
    site: &'static str,
    circle_id: Option<u32>,
    member: Option<&Address>,
) -> ! {
    log!(
        env,
        "contract error: code, message, function, circle_id, member",
        error.code(),
        soroban_sdk::String::from_str(env, error.message()),
        Symbol::new(env, site),
        circle_id,
        member.cloned()
    );
    panic_with_error!(env, error)
}

/// Parses the `| code | `Name` | ... |` rows under the `## `<contract>`` heading of
/// docs/reference/errors.md.
#[cfg(test)]
pub(crate) fn documented_codes(
    docs: &str,
    contract: &str,
) -> std::collections::BTreeSet<(u32, std::string::String)> {
    let heading = std::format!("## `{contract}`");
    let mut in_section = false;
    let mut rows = std::collections::BTreeSet::new();
    for line in docs.lines() {
        if line.starts_with("## ") {
            in_section = line.trim() == heading;
            continue;
        }
        if !in_section {
            continue;
        }
        let cells: std::vec::Vec<&str> = line.split('|').map(str::trim).collect();
        if cells.len() > 3 {
            if let Ok(code) = cells[1].parse::<u32>() {
                rows.insert((code, cells[2].trim_matches('`').into()));
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::Error;
    use std::collections::BTreeSet;
    use std::{format, string::String};

    #[test]
    fn every_error_has_a_unique_code() {
        let codes: BTreeSet<u32> = Error::ALL.iter().map(|e| e.code()).collect();
        assert_eq!(codes.len(), Error::ALL.len(), "two errors share a code");
        assert!(!codes.contains(&0), "0 is not a valid contract error code");
    }

    #[test]
    fn all_lists_every_variant() {
        // `#[contracterror]` can turn any code back into its variant, so this
        // finds a variant that exists but is missing from `ALL`.
        for code in 0..=255u32 {
            let decoded = Error::try_from(soroban_sdk::Error::from_contract_error(code)).ok();
            assert_eq!(
                decoded,
                Error::from_code(code),
                "code {code}: the enum and `Error::ALL` disagree"
            );
        }
    }

    #[test]
    fn every_error_has_a_distinct_message() {
        let messages: BTreeSet<&str> = Error::ALL.iter().map(|e| e.message()).collect();
        assert_eq!(messages.len(), Error::ALL.len());
        assert!(Error::ALL.iter().all(|e| e.message().len() > 10));
    }

    #[test]
    fn codes_round_trip() {
        for e in Error::ALL {
            assert_eq!(Error::from_code(e.code()), Some(e));
        }
        assert_eq!(Error::from_code(0), None);
        assert_eq!(Error::from_code(9_999), None);
    }

    /// The table in docs/reference/errors.md is what SDKs and integrators
    /// read, so it must list exactly the codes and names the contract has.
    #[test]
    fn the_documented_table_matches_the_enum() {
        let docs = include_str!("../../../docs/reference/errors.md");
        let table = crate::errors::documented_codes(docs, "circle");
        let actual: BTreeSet<(u32, String)> = Error::ALL
            .iter()
            .map(|e| (e.code(), format!("{e:?}")))
            .collect();
        assert_eq!(table, actual, "docs/reference/errors.md is out of date");
    }
}
